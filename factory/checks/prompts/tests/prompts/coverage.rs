//! How scope, discovery, and scenarios join: operations by their HTTP route, sources by the
//! files discovery read, and every in-scope item by a scenario or a cited `unsupported` entry.
use crate::support::{Tree, fixture, scenario};
use serde_json::{Value, json};

/// The released client's repository and commit in the discovery fixture.
const CLIENT_BLOB: &str =
    "https://github.com/Azure/azure-sdk-for-python/blob/19bac3b570fbd55754b3c8e6f873663f1b5cf6e0/";

/// From contract 56 the scope passes the content wording rules in the text the coverage matrix
/// copies from the `select-scope` output: each experience it doesn't emulate, with its tradeoffs
/// and sources, alone and in the row the matrix makes from them. A docs attempt can't change that
/// text. The check doesn't read the text the matrix copies from the scenarios or the build.
pub(crate) fn scope_wording_the_matrix_copies_is_checked() {
    let tree = Tree::new("scope-wording");
    let step = "select-scope";
    let under = |contract, scope: &Value| tree.check_under(Some(contract), step, scope, &[]);
    under("56", &fixture(step)).passes(step);

    let mut scope = fixture(step);
    let left_out = &mut scope["experiences"][1];
    assert_eq!(left_out["choice"], "not-emulated");
    left_out["tradeoffs"] = json!("The use case\ndoesn't cascade yet.");
    under("56", &scope).names(
        "select-scope: matrix-wording: experiences[1].tradeoffs: \"yet\" dates the statement.",
    );
    under("54", &scope).passes(step);

    let mut scope = fixture(step);
    scope["experiences"][1]["experience"] = json!("There is a cascade delete.");
    scope["experiences"][1]["sources"][0] =
        json!("https://learn.microsoft.com/today: \"Currently, it cascades.\"");
    let checked = under("56", &scope);
    checked.names("select-scope: matrix-wording: experiences[1].experience: A sentence opens with");
    checked.names("select-scope: matrix-wording: experiences[1].sources: \"currently\" dates");

    // Alone, the rules read this text as a link reference definition and skip its words. In the
    // matrix row it's prose.
    let mut scope = fixture(step);
    scope["experiences"][1]["tradeoffs"] = json!("[Preview]: the portal doesn't show it yet.");
    under("56", &scope)
        .names("select-scope: matrix-wording: experiences[1] matrix row: \"yet\" dates");

    // The matrix copies nothing from an experience the double emulates.
    let mut scope = fixture(step);
    scope["experiences"][0]["tradeoffs"] = json!("The use case needs nothing else yet.");
    under("56", &scope).passes(step);
}

/// A scope operation joins discovery by method and path, so a protocol with no `OpenAPI`
/// operation IDs is still discovered; a route discovery never recorded is not.
pub(crate) fn operations_join_on_method_and_path() {
    let tree = Tree::new("join-route");
    let mut discovery = fixture("discover-behavior");
    for operation in discovery["contract"]["operations"].as_array_mut().unwrap() {
        operation["operation_id"] = json!("none: the protocol publishes no OpenAPI operation IDs");
    }
    tree.check("discover-behavior", &discovery)
        .passes("discover-behavior");

    let mut scope = fixture("select-scope");
    let delete = &mut scope["operations"][3];
    assert_eq!(delete["name"], "ResourceGroups_Delete");
    delete["name"] = json!("Update a resource group's tags");
    delete["method"] = json!("PATCH");
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .names("discover-behavior: operation-undiscovered: Update a resource group's tags");
}

/// A scope written before operations had their own method and path names the route in the
/// operation's name, as the Entra runs do; the check reads the route from there.
pub(crate) fn route_in_the_name_joins_a_pinned_scope() {
    let tree = Tree::new("join-name");
    let mut scope = fixture("select-scope");
    let mut discovery = fixture("discover-behavior");
    scope["operations"].as_array_mut().unwrap().push(json!({
        "name": "Acquire an app-only token: POST /{tenant}/oauth2/v2.0/token; grant_type=client_credentials",
        "plane": "identity",
        "api_version": "none",
        "source": { "location": "https://learn.microsoft.com/entra/identity-platform/v2-oauth2-client-creds-grant-flow", "retrieved_on": "2026-12-12" }
    }));
    let token = json!({
        "operation_id": "none: the v2.0 token endpoint publishes no OpenAPI description",
        "method": "POST",
        "path": "/{tenant}/oauth2/v2.0/token",
        "api_version": "none",
        "long_running": false,
        "pageable": false,
        "examples": []
    });
    discovery["contract"]["operations"]
        .as_array_mut()
        .unwrap()
        .push(token);
    tree.check_pinned("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");

    discovery["contract"]["operations"][4]["path"] = json!("/{tenant}/oauth2/v2.0/authorize");
    tree.check_pinned("discover-behavior", &discovery, &[("select-scope", &scope)])
        .names("discover-behavior: operation-undiscovered: Acquire an app-only token");
}

/// Discovery records a released client's repository and commit once and the files it read
/// relative to them; a scenario that cites the composed blob URL cites a file discovery read.
pub(crate) fn composed_client_source_traces() {
    let tree = Tree::new("composed");
    let text = fixture("discover-behavior").to_string();
    assert!(text.contains(CLIENT_BLOB));
    let discovery: Value = serde_json::from_str(&text.replace(CLIENT_BLOB, "")).unwrap();
    assert_eq!(
        discovery["clients"][0]["repository"],
        "https://github.com/Azure/azure-sdk-for-python"
    );
    tree.check_with(
        "write-and-validate-scenarios",
        &fixture("write-and-validate-scenarios"),
        &[("discover-behavior", &discovery)],
    )
    .passes("write-and-validate-scenarios");

    let mut moved = discovery;
    moved["clients"][0]["commit"] = json!("0000000000000000000000000000000000000000");
    tree.check_with(
        "write-and-validate-scenarios",
        &fixture("write-and-validate-scenarios"),
        &[("discover-behavior", &moved)],
    )
    .names("write-and-validate-scenarios: untraced-source: rg-check-existence-absent");
}

/// A recording named once by repository and commit.
const RECORDINGS: &str = "https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords";

/// .NET recording names carry brackets and parentheses, which a blob URL percent-encodes; a
/// scenario that cites the encoded URL cites the file discovery read, and only that file.
pub(crate) fn encoded_recording_name_traces() {
    let tree = Tree::new("encoded");
    let mut discovery = fixture("discover-behavior");
    let recording = |path: &str| {
        json!({
            "repository": "Azure/azure-sdk-assets",
            "commit": "dd685d29e8f61af94e434e37f5d604521e073f15",
            "path": format!("net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/{path}"),
            "client": { "language": ".NET", "package": "Azure.ResourceManager", "version": "1.13.0" },
            "operations": ["ResourceGroups_Delete"],
        })
    };
    discovery["observations"]["recordings"] = json!([
        recording("ResourceGroupOperationsTests/DeleteRg[2022-09-01].json"),
        recording("TenantCollectionTests/List().json"),
    ]);
    let cite = |location: &str| {
        let mut scenarios = fixture("write-and-validate-scenarios");
        scenarios["scenarios"][3]["case"]["source"]["location"] = json!(location);
        scenarios
    };
    let id = fixture("write-and-validate-scenarios")["scenarios"][3]["case"]["id"].clone();
    for read in [
        "ResourceGroupOperationsTests/DeleteRg%5B2022-09-01%5D.json",
        "TenantCollectionTests/List%28%29.json",
    ] {
        tree.check_with(
            "write-and-validate-scenarios",
            &cite(&format!("{RECORDINGS}/{read}")),
            &[("discover-behavior", &discovery)],
        )
        .passes("write-and-validate-scenarios");
    }
    tree.check_with(
        "write-and-validate-scenarios",
        &cite(&format!(
            "{RECORDINGS}/ResourceGroupOperationsTests/DeleteRg%5B2024-11-01%5D.json"
        )),
        &[("discover-behavior", &discovery)],
    )
    .names(&format!(
        "write-and-validate-scenarios: untraced-source: {}",
        id.as_str().unwrap()
    ));
}

/// Removes `item` from every scenario's `covers` list.
fn uncover(scenarios: &mut Value, item: &str) {
    for entry in scenarios["scenarios"].as_array_mut().unwrap() {
        entry["covers"]
            .as_array_mut()
            .unwrap()
            .retain(|c| c != item);
    }
}

/// Every operation and discovered experience in scope has a scenario, or an `unsupported`
/// entry whose sources discovery read.
pub(crate) fn every_scope_item_has_a_scenario() {
    let tree = Tree::new("coverage");
    let mut uncovered = fixture("write-and-validate-scenarios");
    uncover(&mut uncovered, "ResourceGroups_List");
    tree.check("write-and-validate-scenarios", &uncovered)
        .names("write-and-validate-scenarios: scope-uncovered: ResourceGroups_List");

    let read = "https://github.com/Azure/azure-rest-api-specs/blob/2e5d83cb6120f521e833f7dfc56f6397592581dd/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json#L831";
    let mut declared = uncovered.clone();
    declared["unsupported"].as_array_mut().unwrap().push(json!({
        "item": "ResourceGroups_List",
        "reason": "Paging is out of this build's scope.",
        "sources": [read]
    }));
    tree.check("write-and-validate-scenarios", &declared)
        .passes("write-and-validate-scenarios");

    let mut unread = declared;
    let last = unread["unsupported"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    last["sources"] = json!(["https://example.org/unread.md"]);
    tree.check("write-and-validate-scenarios", &unread)
        .names("write-and-validate-scenarios: untraced-source: unsupported ResourceGroups_List");

    let experience = fixture("select-scope")["experiences"][0]["experience"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut silent = fixture("write-and-validate-scenarios");
    uncover(&mut silent, &experience);
    tree.check("write-and-validate-scenarios", &silent)
        .names(&format!(
            "write-and-validate-scenarios: scope-uncovered: {experience}"
        ));

    let mut stray = fixture("write-and-validate-scenarios");
    scenario(&mut stray, "rg-delete")["covers"] = json!(["ResourceGroups_Update"]);
    tree.check("write-and-validate-scenarios", &stray).names(
        "write-and-validate-scenarios: unknown-scope-item: rg-delete: ResourceGroups_Update",
    );
}

/// Released clients send one operation at different API versions, so a scope operation declares
/// each of them, and from contract 12 a scenario covers it at any one it declares and at no
/// other. A single version stays a string, as scopes written before the list were.
pub(crate) fn operations_declare_each_api_version() {
    let tree = Tree::new("api-versions");
    let mut scope = fixture("select-scope");
    assert_eq!(scope["operations"][3]["name"], "ResourceGroups_Delete");
    let mut stray = fixture("write-and-validate-scenarios");
    scenario(&mut stray, "rg-delete")["case"]["api_version"] = json!("2021-04-01");
    tree.check("select-scope", &scope).passes("select-scope");
    tree.check_with(
        "write-and-validate-scenarios",
        &stray,
        &[("select-scope", &scope)],
    )
    .names(
        "write-and-validate-scenarios: api-version-undeclared: rg-delete: ResourceGroups_Delete \
         at 2021-04-01; the scope declares it at 2022-09-01",
    );
    // A run that started under contract 11 wrote its scenarios when its scope could list only
    // one version, so its check accepts a version the scope doesn't list.
    tree.check_under(
        Some("11"),
        "write-and-validate-scenarios",
        &stray,
        &[("select-scope", &scope)],
    )
    .passes("write-and-validate-scenarios");

    scope["operations"][3]["api_version"] = json!(["2022-09-01", "2021-04-01"]);
    tree.check("select-scope", &scope).passes("select-scope");
    for version in [
        "2022-09-01",
        "2021-04-01",
        "2021-04-01, 2022-09-01",
        "omitted",
    ] {
        let mut scenarios = fixture("write-and-validate-scenarios");
        scenario(&mut scenarios, "rg-delete")["case"]["api_version"] = json!(version);
        tree.check_with(
            "write-and-validate-scenarios",
            &scenarios,
            &[("select-scope", &scope)],
        )
        .passes("write-and-validate-scenarios");
    }
    for version in ["2020-06-01", "2021-04-01, 2020-06-01"] {
        let mut scenarios = fixture("write-and-validate-scenarios");
        scenario(&mut scenarios, "rg-delete")["case"]["api_version"] = json!(version);
        tree.check_with(
            "write-and-validate-scenarios",
            &scenarios,
            &[("select-scope", &scope)],
        )
        .names(
            "write-and-validate-scenarios: api-version-undeclared: rg-delete: \
             ResourceGroups_Delete at 2020-06-01; the scope declares it at 2022-09-01, 2021-04-01",
        );
    }

    for versions in [
        json!([]),
        json!(["2022-09-01", "2022-09-01"]),
        json!(["latest"]),
    ] {
        scope["operations"][3]["api_version"] = versions;
        tree.check("select-scope", &scope)
            .names("select-scope: schema-invalid: /operations/3/api_version");
    }

    // A case's version list names a version in every entry, and `omitted` only stands alone.
    // Contract 11 keeps accepting them.
    let scope = fixture("select-scope");
    for version in [",", "2022-09-01,", " , 2022-09-01", "omitted, 2022-09-01"] {
        let mut scenarios = fixture("write-and-validate-scenarios");
        scenario(&mut scenarios, "rg-delete")["case"]["api_version"] = json!(version);
        let inputs = [("select-scope", &scope)];
        tree.check_with("write-and-validate-scenarios", &scenarios, &inputs)
            .names(&format!(
                "write-and-validate-scenarios: api-version-malformed: rg-delete: `{version}`"
            ));
        tree.check_under(
            Some("11"),
            "write-and-validate-scenarios",
            &scenarios,
            &inputs,
        )
        .passes("write-and-validate-scenarios");
    }
}

/// A negative case can show the service refuses an API version it doesn't serve: it names that
/// version in `refused_api_version`, so the scope needn't declare a version the fake must not
/// serve. Only a negative case that sends the version, at one no covered operation declares, may
/// name it.
pub(crate) fn negative_cases_name_the_version_they_refuse() {
    let tree = Tree::new("refused-api-version");
    let scope = fixture("select-scope");
    let check = |kind: &str, version: &str, refused: Option<&str>| {
        let mut scenarios = fixture("write-and-validate-scenarios");
        let entry = scenario(&mut scenarios, "rg-delete");
        entry["case"]["kind"] = json!(kind);
        entry["case"]["api_version"] = json!(version);
        if let Some(refused) = refused {
            entry["refused_api_version"] = json!(refused);
        }
        tree.check_with(
            "write-and-validate-scenarios",
            &scenarios,
            &[("select-scope", &scope)],
        )
    };
    check("negative", "2015-01-01", Some("2015-01-01")).passes("write-and-validate-scenarios");
    check("negative", "2015-01-01, 2022-09-01", Some("2015-01-01"))
        .passes("write-and-validate-scenarios");

    let undeclared = "write-and-validate-scenarios: api-version-undeclared: rg-delete: \
                      ResourceGroups_Delete at 2015-01-01; the scope declares it at 2022-09-01";
    check("negative", "2015-01-01", None).names(undeclared);
    check("positive", "2015-01-01", None).names(undeclared);
    check("positive", "2015-01-01", Some("2015-01-01")).names(
        "write-and-validate-scenarios: api-version-refusal-invalid: rg-delete: it refuses \
         2015-01-01, but its case is positive, not negative",
    );
    check("negative", "2015-01-01", Some("2014-04-01")).names(
        "write-and-validate-scenarios: api-version-refusal-invalid: rg-delete: it refuses \
         2014-04-01, but its case sends 2015-01-01",
    );
    check("negative", "2022-09-01", Some("2022-09-01")).names(
        "write-and-validate-scenarios: api-version-refusal-invalid: rg-delete: it refuses \
         2022-09-01, but the scope declares ResourceGroups_Delete at it",
    );
    for placeholder in ["omitted", "none"] {
        check("negative", placeholder, Some(placeholder)).names(
            "write-and-validate-scenarios: schema-invalid: /scenarios/5/refused_api_version",
        );
    }
}

/// A run whose workflow passes no `--contract` runs under contract 1, so the fields contract 2
/// adds don't fail its steps; contract 2 requires them.
pub(crate) fn pinned_runs_keep_their_contract() {
    let tree = Tree::new("pinned");
    let mut scope = fixture("select-scope");
    for operation in scope["operations"].as_array_mut().unwrap() {
        let operation = operation.as_object_mut().unwrap();
        operation.remove("method");
        operation.remove("path");
    }
    tree.check_pinned("select-scope", &scope, &[])
        .passes("select-scope");
    tree.check("select-scope", &scope)
        .names("select-scope: evidence-missing: ");

    let mut build = fixture("build-the-fake");
    let open = scenario(&mut build, "rg-created-vs-existing");
    open.as_object_mut().unwrap().remove("reason");
    tree.check_pinned("build-the-fake", &build, &[])
        .passes("build-the-fake");
    tree.check("build-the-fake", &build)
        .names("build-the-fake: reason-missing: rg-created-vs-existing");
}

/// Contract 1 requires every field the base step check requires, so a pinned run records the
/// experiences in scope and discovery, the suite it evaluated, and the pull request it published.
pub(crate) fn contract_one_keeps_the_base_fields() {
    let tree = Tree::new("contract-one");
    let mut scope = fixture("select-scope");
    scope.as_object_mut().unwrap().remove("experiences");
    tree.check_pinned("select-scope", &scope, &[])
        .names("select-scope: evidence-missing: ");

    let mut discovery = fixture("discover-behavior");
    discovery.as_object_mut().unwrap().remove("experiences");
    tree.check_pinned("discover-behavior", &discovery, &[])
        .names("discover-behavior: evidence-missing: ");

    let mut evaluation = fixture("check-and-repair");
    evaluation["package"]
        .as_object_mut()
        .unwrap()
        .remove("suite");
    tree.check_pinned("check-and-repair", &evaluation, &[])
        .names("check-and-repair: evidence-missing: ");

    let mut result = fixture("publish-results");
    result.as_object_mut().unwrap().remove("pull_request");
    tree.check_pinned("publish-results", &result, &[])
        .names("publish-results: evidence-missing: ");
}
