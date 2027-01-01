//! Every item the use case puts in scope is accounted for. Select-scope quotes each one as a
//! requirement with the fields and behaviors it names, or sets it aside with a reason. The
//! scenarios cover each requirement and each name, or list it as unsupported with a source.
use crate::support::{Tree, WORKFLOW, fixture, repo, scenario};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// A file of the use-case coverage fixture.
fn coverage(name: &str) -> PathBuf {
    repo()
        .join("factory/fixtures/prompts/service-build/use-case-coverage")
        .join(name)
}

/// An excerpt of a Resource Manager use case, as the markdown text the step reads.
fn use_case() -> Value {
    Value::String(fs::read_to_string(coverage("use-case.md")).unwrap())
}

/// The fixture scope, accounting for the excerpt instead of the fixture use case.
fn scope() -> Value {
    let accounted: Value =
        serde_json::from_slice(&fs::read(coverage("requirements.json")).unwrap()).unwrap();
    let mut scope = fixture("select-scope");
    scope["requirements"] = accounted["requirements"].clone();
    scope["set_aside"] = accounted["set_aside"].clone();
    scope
}

/// The requirement with `id` in a scope.
fn requirement<'a>(scope: &'a mut Value, id: &str) -> &'a mut Value {
    scope["requirements"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["id"] == id)
        .unwrap()
}

/// Select-scope accounts for every paragraph, list item, and table row of the use case: each
/// one is quoted whole as a requirement, or set aside with a reason. A requirement names every
/// code span it quotes, as something to assert or as context, and names nothing it doesn't quote.
/// Contract 3 requires the accounting and the use case to check it against; a run on an earlier
/// contract passes select-scope without either.
pub(crate) fn scope_accounts_for_the_use_case() {
    let tree = Tree::new("use-case-scope");
    let use_case = use_case();
    let check = |scope: &Value| tree.check_with("select-scope", scope, &[("use-case", &use_case)]);
    check(&scope()).passes("select-scope");

    let mut dropped = scope();
    dropped["requirements"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["id"] != "unsupported-api-version");
    check(&dropped).names(
        "select-scope: use-case-unaccounted: The documented unsupported-api-version error body.",
    );

    let mut unclassified = scope();
    requirement(&mut unclassified, "metadata-fields")["names"]
        .as_array_mut()
        .unwrap()
        .retain(|name| name != "keyVaultDns");
    check(&unclassified).names("select-scope: name-unclassified: metadata-fields: keyVaultDns");

    let mut unquoted = scope();
    requirement(&mut unquoted, "request-ids")["names"]
        .as_array_mut()
        .unwrap()
        .push(json!("x-ms-ratelimit-remaining-subscription-reads"));
    check(&unquoted).names(
        "select-scope: name-not-quoted: request-ids: x-ms-ratelimit-remaining-subscription-reads",
    );

    let mut reworded = scope();
    requirement(&mut reworded, "signin-python")["quote"] =
        json!("azure-identity `ClientSecretCredential` (Python) calling Resource Manager.");
    check(&reworded).names("select-scope: quote-not-in-use-case: signin-python");

    let mut bundled = scope();
    let python = requirement(&mut bundled, "signin-python")["quote"]
        .as_str()
        .unwrap()
        .to_owned();
    let dotnet = requirement(&mut bundled, "signin-dotnet");
    dotnet["quote"] = json!(format!("{} {python}", dotnet["quote"].as_str().unwrap()));
    check(&bundled).names("select-scope: quote-not-one-block: signin-dotnet");

    let mut unknown = scope();
    unknown["set_aside"][2]["heading"] = json!("Sources");
    check(&unknown).names("select-scope: heading-not-in-use-case: Sources");

    let without_use_case = |scope: &Value, contract: &str| {
        let output = tree.write("scope", scope);
        let output = output.to_str().unwrap();
        let step = [
            "--workflow",
            WORKFLOW,
            "--step",
            "select-scope",
            "--output",
            output,
        ];
        tree.prompts(&[&step[..], &["--contract", contract]].concat())
    };
    without_use_case(&scope(), "3").names("select-scope: use-case-missing: ");
    let mut earlier = scope();
    let fields = earlier.as_object_mut().unwrap();
    fields.remove("requirements");
    fields.remove("set_aside");
    check(&earlier).names("select-scope: evidence-missing: ");
    without_use_case(&earlier, "2").passes("select-scope");
    without_use_case(&scope(), "2").passes("select-scope");
}

/// A requirement or set-aside quote of a list item may keep the item's marker or drop it, as the
/// select-scope prompt says, including a numbered item inside a block quote. A quote with other
/// text still fails.
pub(crate) fn quote_may_keep_a_list_marker() {
    let tree = Tree::new("use-case-marker");
    let use_case =
        json!("# Design\n\nServe the directory.\n\n> 2. **Providers.** Serve the provider list.\n");
    let check = |field: &str, quote: &str| {
        let mut scope = scope();
        scope["requirements"] = json!([{
            "id": "directory",
            "quote": "Serve the directory.",
            "names": ["directory"],
            "context": []
        }]);
        scope["set_aside"] = json!([]);
        let entry = if field == "requirements" {
            json!({ "id": "providers-step", "quote": quote, "names": ["Providers"], "context": [] })
        } else {
            json!({ "quote": quote, "reason": "It describes the design." })
        };
        scope[field].as_array_mut().unwrap().push(entry);
        tree.check_with("select-scope", &scope, &[("use-case", &use_case)])
    };

    for field in ["requirements", "set_aside"] {
        check(field, "**Providers.** Serve the provider list.").passes("select-scope");
        check(field, "2. **Providers.** Serve the provider list.").passes("select-scope");
    }

    let reworded = check("requirements", "2. **Providers.** Serve a provider list.");
    reworded.names("select-scope: quote-not-in-use-case: providers-step");
    reworded.names("select-scope: use-case-unaccounted: **Providers.** Serve the provider list.");
}

/// The scope items the fixture scenarios cover, retargeted from the fixture use case's
/// requirements to the excerpt's.
fn retargeted() -> Value {
    let mut scenarios = fixture("write-and-validate-scenarios");
    for entry in scenarios["scenarios"].as_array_mut().unwrap() {
        let covers = entry["covers"].as_array_mut().unwrap();
        if covers
            .iter()
            .any(|item| item == "rg-create-check-list" || item == "rg-delete")
        {
            covers.retain(|item| item != "rg-create-check-list" && item != "rg-delete");
            covers.push(json!("rg-operations"));
        }
    }
    scenario(&mut scenarios, "rg-list-follows-next-link")["case"]["expected_result"] = json!(
        "Every resource group that matches the $filter appears once across the pages. The client sends GET to the first page's nextLink and stops at the page without nextLink."
    );
    scenarios
}

/// A required scenario like the list scenario, with `id`, `action`, and `expected` instead.
fn like_list(scenarios: &Value, id: &str, action: &str, expected: Value) -> Value {
    let mut entry = scenarios["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["case"]["id"] == "rg-list-follows-next-link")
        .unwrap()
        .clone();
    entry["case"]["id"] = json!(id);
    entry["case"]["action"] = json!(action);
    entry["case"]["expected_result"] = expected;
    entry["covers"] = json!([id]);
    entry
}

/// An open scenario for one sign-in requirement: the question is open, so it can't lock.
fn open_sign_in(scenarios: &Value, id: &str, action: &str) -> Value {
    let question = json!({ "status": "undetermined", "investigation": id });
    let mut entry = like_list(scenarios, id, action, question);
    entry["validation"] = json!({
        "kind": "open",
        "investigation": id,
        "reason": "No source shows the token the local authority issues to this credential."
    });
    entry["locked"] = json!(false);
    entry
}

/// The Resource Manager specification the excerpt's scenarios cite.
const SPEC: &str = "https://github.com/Azure/azure-rest-api-specs/blob/2e5d83cb6120f521e833f7dfc56f6397592581dd/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json";

/// A required scenario that lists resource groups with `$top`, which the specification defines
/// for `ResourceGroups_List` and the released client sends when the caller sets `top`.
fn list_top(scenarios: &Value) -> Value {
    let operations = "https://github.com/Azure/azure-sdk-for-python/blob/19bac3b570fbd55754b3c8e6f873663f1b5cf6e0/sdk/resources/azure-mgmt-resource/azure/mgmt/resource/resources/v2022_09_01/operations/_operations.py";
    let mut top = like_list(
        scenarios,
        "rg-list-top",
        "list(top=1).by_page() sends GET /subscriptions/{subscriptionId}/resourcegroups?$top=1&api-version=2022-09-01, and the test reads the first page.",
        json!("Status 200, and the first page's value holds at most one resource group."),
    );
    top["covers"] = json!(["ResourceGroups_List", "rg-operations"]);
    top["case"]["initial_state"] =
        json!("The subscription holds two of the test's resource groups.");
    top["case"]["source"]["location"] = json!(format!("{SPEC}#L846-L853"));
    top["case"]["source"]["version"] = json!("2e5d83cb6120f521e833f7dfc56f6397592581dd");
    top["case"]["comparison_rules"] = json!(
        "Compare the number of resource groups on the first page. nextLink and later pages aren't compared, because the specification doesn't say whether the service pages a result it limits."
    );
    top["validation"]["basis"] = json!([
        format!("{SPEC}#L846-L853"),
        format!("{operations}#L2467-L2468"),
        format!("{operations}#L11064-L11065")
    ]);
    top
}

/// The scenarios step's output must cover every requirement the scope quotes from the use case,
/// by a required scenario whose action or expected result mentions each field or behavior the
/// requirement names, or by an `unsupported` entry with a source. This is the case where a
/// scenarios step dropped the request-ID headers, the unsupported api-version error, `$top`, and
/// both `ClientSecretCredential` sign-ins, and narrowed the metadata scenario to three of the
/// fields the use case names. A name that only a comparison rule mentions isn't covered.
pub(crate) fn scenarios_cover_every_use_case_item() {
    let tree = Tree::new("use-case-scenarios");
    let scope = scope();
    let check = |scenarios: &Value| {
        tree.check_with(
            "write-and-validate-scenarios",
            scenarios,
            &[("select-scope", &scope)],
        )
    };
    let mut narrowed = retargeted();
    let metadata = like_list(
        &narrowed,
        "metadata-fields",
        "az cloud register --endpoint-resource-manager sends GET /metadata/endpoints?api-version=2022-09-01.",
        json!(
            "Status 200 with a JSON body whose name, authentication.loginEndpoint, and authentication.audiences[0] the CLI maps into the registered cloud."
        ),
    );
    narrowed["scenarios"].as_array_mut().unwrap().push(metadata);
    let found = check(&narrowed);
    for id in [
        "signin-dotnet",
        "signin-python",
        "unsupported-api-version",
        "request-ids",
        "correlation-echo",
    ] {
        found.names(&format!(
            "write-and-validate-scenarios: requirement-uncovered: {id}"
        ));
    }
    found.names("write-and-validate-scenarios: requirement-narrowed: rg-operations: $top");
    for name in [
        "resourceManager",
        "microsoftGraphResourceId",
        "suffixes",
        "keyVaultDns",
    ] {
        found.names(&format!(
            "write-and-validate-scenarios: requirement-narrowed: metadata-fields: {name}"
        ));
    }

    let mut complete = narrowed;
    scenario(&mut complete, "metadata-fields")["case"]["expected_result"] = json!(
        "Status 200 with a JSON body whose name, authentication.loginEndpoint, authentication.audiences[0], resourceManager, microsoftGraphResourceId, and suffixes.keyVaultDns the CLI maps into the registered cloud."
    );
    let added = [
        open_sign_in(
            &complete,
            "signin-dotnet",
            "Azure.Identity ClientSecretCredential gets a token from the local authority, and Azure.ResourceManager lists subscriptions with it.",
        ),
        open_sign_in(
            &complete,
            "signin-python",
            "azure-identity ClientSecretCredential gets a token from the local authority, and azure-mgmt-resource lists resource groups with it.",
        ),
        like_list(
            &complete,
            "request-ids",
            "list() sends GET /subscriptions/{subscriptionId}/resourcegroups?api-version=2022-09-01 with an x-ms-correlation-request-id header.",
            json!(
                "The response carries an x-ms-request-id header and the x-ms-correlation-request-id the request sent."
            ),
        ),
    ];
    let mut ids = added[2].clone();
    ids["covers"] = json!(["request-ids", "correlation-echo"]);
    let top = list_top(&complete);
    let list = complete["scenarios"].as_array_mut().unwrap();
    list.extend([added[0].clone(), added[1].clone(), ids, top]);
    complete["unsupported"].as_array_mut().unwrap().push(json!({
        "item": "unsupported-api-version",
        "reason": "The specification defines api-version as a required string with no error of its own, and ResourceGroups_List answers every error with the generic CloudError, so it publishes no body for an unsupported api-version.",
        "sources": [
            format!("{SPEC}#L3334-L3340"),
            format!("{SPEC}#L2123-L2131"),
            format!("{SPEC}#L868-L873")
        ]
    }));
    check(&complete).passes("write-and-validate-scenarios");

    let mut ignored = complete.clone();
    let metadata = &mut scenario(&mut ignored, "metadata-fields")["case"];
    metadata["expected_result"] = json!(
        "Status 200 with a JSON body whose name, authentication.loginEndpoint, authentication.audiences[0], resourceManager, microsoftGraphResourceId, and suffixes the CLI maps into the registered cloud."
    );
    metadata["comparison_rules"] = json!("Compare the mapped fields exactly; ignore keyVaultDns.");
    check(&ignored)
        .names("write-and-validate-scenarios: requirement-narrowed: metadata-fields: keyVaultDns");

    let mut optional = complete;
    scenario(&mut optional, "request-ids")["required"] = json!(false);
    check(&optional).names("write-and-validate-scenarios: requirement-uncovered: request-ids");
}
