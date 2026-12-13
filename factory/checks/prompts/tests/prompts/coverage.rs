//! How scope, discovery, and scenarios join: operations by their HTTP route, sources by the
//! files discovery read, and every in-scope item by a scenario or a cited `unsupported` entry.
use crate::support::{Tree, fixture, scenario};
use serde_json::{Value, json};

/// The released client's repository and commit in the discovery fixture.
const CLIENT_BLOB: &str =
    "https://github.com/Azure/azure-sdk-for-python/blob/19bac3b570fbd55754b3c8e6f873663f1b5cf6e0/";

const EXTENSION_REPOSITORY: &str = "https://github.com/microsoft/azure-devops-extension-sdk";
const EXTENSION_COMMIT: &str = "1111111111111111111111111111111111111111";
const COMMAND_REPOSITORY: &str = "https://github.com/microsoft/tfs-cli";
const COMMAND_COMMIT: &str = "2222222222222222222222222222222222222222";

fn non_http_clients() -> (Value, Value) {
    let mut scope = fixture("select-scope");
    let mut discovery = fixture("discover-behavior");
    for (package, version, kind, operation, source, repository, commit) in [
        (
            "azure-devops-extension-sdk",
            "5.0.0",
            "frame-rpc",
            "initialHandshake",
            "src/SDK.ts",
            EXTENSION_REPOSITORY,
            EXTENSION_COMMIT,
        ),
        (
            "tfx-cli",
            "0.24.2",
            "command",
            "tfx extension create",
            "app/exec/extension/create.ts",
            COMMAND_REPOSITORY,
            COMMAND_COMMIT,
        ),
    ] {
        let client = json!({ "language": "JavaScript", "package": package, "version": version });
        scope["clients"]
            .as_array_mut()
            .unwrap()
            .push(client.clone());
        let mut analyzed = discovery["clients"][0].clone();
        analyzed["client"] = client;
        analyzed["repository"] = json!(repository);
        analyzed["commit"] = json!(commit);
        if kind == "frame-rpc" {
            analyzed["dependencies"] =
                json!("none: the extension SDK package declares no dependencies");
        }
        analyzed["call_shapes"] = json!([{
            "kind": kind,
            "operation": operation,
            "arguments": [],
            "source": source,
        }]);
        discovery["clients"].as_array_mut().unwrap().push(analyzed);
    }
    (scope, discovery)
}

/// Frame RPC and local commands satisfy client analysis without invented HTTP requests;
/// omitting either pinned client still fails.
pub(crate) fn non_http_clients_are_analyzed() {
    let tree = Tree::new("non-http-clients");
    let (scope, mut discovery) = non_http_clients();
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");
    discovery["clients"].as_array_mut().unwrap().pop();
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .names("discover-behavior: client-unanalyzed: tfx-cli 0.24.2");
}

/// Every call has evidence for its own protocol. Empty, incomplete, unknown, and mixed
/// protocol shapes fail rather than allowing a client to bypass discovery.
pub(crate) fn call_shapes_require_protocol_evidence() {
    let tree = Tree::new("call-shapes");
    let (scope, discovery) = non_http_clients();
    for field in ["kind", "operation", "arguments", "source"] {
        let mut missing = discovery.clone();
        missing["clients"][1]["call_shapes"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert_eq!(
            tree.check_with("discover-behavior", &missing, &[("select-scope", &scope)])
                .code,
            Some(1),
            "expected missing non-HTTP call evidence for {field}"
        );
    }
    for field in ["method", "path", "query", "headers", "source"] {
        let mut missing = discovery.clone();
        missing["clients"][0]["call_shapes"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert_eq!(
            tree.check_with("discover-behavior", &missing, &[("select-scope", &scope)])
                .code,
            Some(1),
            "expected missing HTTP call evidence for {field}"
        );
    }
    for (field, value) in [
        ("kind", json!("unknown")),
        ("source", json!("")),
        ("method", json!("POST")),
    ] {
        let mut invalid = discovery.clone();
        invalid["clients"][1]["call_shapes"][0][field] = value;
        tree.check_with("discover-behavior", &invalid, &[("select-scope", &scope)])
            .names("discover-behavior: schema-invalid: ");
    }
    for index in [0, 1, 2] {
        let mut empty = discovery.clone();
        empty["clients"][index]["call_shapes"] = json!([]);
        tree.check_with("discover-behavior", &empty, &[("select-scope", &scope)])
            .names("discover-behavior: schema-invalid: ");
    }
}

/// Scenario citations compose a non-HTTP call's relative source with its analyzed client's
/// repository and commit, and reject a source discovery did not read.
pub(crate) fn non_http_client_sources_trace() {
    let tree = Tree::new("non-http-sources");
    let (_, discovery) = non_http_clients();
    for (repository, commit, other_commit, path) in [
        (
            EXTENSION_REPOSITORY,
            EXTENSION_COMMIT,
            COMMAND_COMMIT,
            "src/SDK.ts",
        ),
        (
            COMMAND_REPOSITORY,
            COMMAND_COMMIT,
            EXTENSION_COMMIT,
            "app/exec/extension/create.ts",
        ),
    ] {
        let mut scenarios = fixture("write-and-validate-scenarios");
        scenarios["scenarios"][0]["case"]["source"]["location"] =
            json!(format!("{repository}/blob/{commit}/{path}"));
        tree.check_with(
            "write-and-validate-scenarios",
            &scenarios,
            &[("discover-behavior", &discovery)],
        )
        .passes("write-and-validate-scenarios");
        for unread in [
            format!("{CLIENT_BLOB}{path}"),
            format!("{repository}/blob/{other_commit}/{path}"),
            format!("{repository}/blob/{commit}/src/unread.ts"),
        ] {
            scenarios["scenarios"][0]["case"]["source"]["location"] = json!(unread);
            tree.check_with(
                "write-and-validate-scenarios",
                &scenarios,
                &[("discover-behavior", &discovery)],
            )
            .names("write-and-validate-scenarios: untraced-source: ");
        }
    }
}

/// A file passed to an RPC or command is not evidence that discovery read it, whether
/// expressed as a repository-relative path or a full URL.
pub(crate) fn non_http_arguments_do_not_trace_sources() {
    let tree = Tree::new("non-http-arguments");
    let (_, discovery) = non_http_clients();
    for (index, repository, commit) in [
        (1, EXTENSION_REPOSITORY, EXTENSION_COMMIT),
        (2, COMMAND_REPOSITORY, COMMAND_COMMIT),
    ] {
        for argument in [
            "vss-extension.json".to_owned(),
            format!("{repository}/blob/{commit}/src/unread.ts"),
        ] {
            let location = if argument.starts_with("https://") {
                argument.clone()
            } else {
                format!("{repository}/blob/{commit}/{argument}")
            };
            for (field, value) in [
                ("arguments", json!([argument])),
                ("operation", json!(argument)),
            ] {
                let mut discovery = discovery.clone();
                discovery["clients"][index]["call_shapes"][0][field] = value;
                let mut scenarios = fixture("write-and-validate-scenarios");
                scenarios["scenarios"][0]["case"]["source"]["location"] = json!(location);
                tree.check_with(
                    "write-and-validate-scenarios",
                    &scenarios,
                    &[("discover-behavior", &discovery)],
                )
                .names("write-and-validate-scenarios: untraced-source: ");
            }
        }
    }
}

/// Dependency analysis is either a nonempty resolved list or an explicit reason that
/// the client has none; an empty list cannot silently skip analysis.
pub(crate) fn client_dependencies_require_analysis_or_reason() {
    let tree = Tree::new("client-dependencies");
    let (scope, discovery) = non_http_clients();
    for index in [0, 1, 2] {
        for invalid in [json!([]), json!("none:"), json!("none:   ")] {
            let mut missing = discovery.clone();
            missing["clients"][index]["dependencies"] = invalid;
            tree.check_with("discover-behavior", &missing, &[("select-scope", &scope)])
                .names("discover-behavior: schema-invalid: ");
        }
        let mut explained = discovery.clone();
        explained["clients"][1]["dependencies"] =
            json!("none: the extension SDK package declares no dependencies");
        explained["clients"][index]["dependencies"] =
            json!("none: this client package declares no dependencies");
        tree.check_with("discover-behavior", &explained, &[("select-scope", &scope)])
            .passes("discover-behavior");
    }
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
    declared["unsupported"] = json!([{
        "item": "ResourceGroups_List",
        "reason": "Paging is out of this build's scope.",
        "sources": [read]
    }]);
    tree.check("write-and-validate-scenarios", &declared)
        .passes("write-and-validate-scenarios");

    let mut unread = declared;
    unread["unsupported"][0]["sources"] = json!(["https://example.org/unread.md"]);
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

/// A run pinned to the first workflow passes its validations without `--contract`, so the
/// fields this contract added don't fail its earlier steps; the current contract requires them.
pub(crate) fn pinned_runs_keep_their_contract() {
    let tree = Tree::new("pinned");
    let mut scope = fixture("select-scope");
    scope.as_object_mut().unwrap().remove("experiences");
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

    let mut evaluation = fixture("check-and-repair");
    evaluation["package"]
        .as_object_mut()
        .unwrap()
        .remove("suite");
    tree.check_pinned("check-and-repair", &evaluation, &[])
        .passes("check-and-repair");
    tree.check("check-and-repair", &evaluation)
        .names("check-and-repair: evidence-missing: ");
}
