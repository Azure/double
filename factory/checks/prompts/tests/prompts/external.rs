//! Operations a released client calls on another service, such as the token endpoint or ARM
//! cloud metadata: discovery records each one with the service that provides it and the client
//! source that calls it, and the scenarios leave its behavior to that service's run.
use crate::support::{Tree, fixture, scenario};
use serde_json::{Value, json};

/// The scope's name for the other service's operation.
pub(crate) const TOKEN: &str = "Acquire a token with a client secret";

/// The file in the released client's repository, at its pinned commit, that sends the request.
pub(crate) const CALLER: &str = "https://github.com/Azure/azure-sdk-for-python/blob/19bac3b570fbd55754b3c8e6f873663f1b5cf6e0/sdk/identity/azure-identity/azure/identity/_internal/aad_client_base.py";

/// The scope fixture with the token request in scope, provided by `provider` when one is named.
pub(crate) fn scope_with_token(provider: Option<&str>) -> Value {
    let mut scope = fixture("select-scope");
    let mut token = json!({
        "name": TOKEN,
        "method": "POST",
        "path": "/{tenant}/oauth2/v2.0/token",
        "plane": "identity",
        "api_version": "none",
        "source": { "location": "https://learn.microsoft.com/entra/identity-platform/v2-oauth2-client-creds-grant-flow", "retrieved_on": "2026-12-12" }
    });
    if let Some(provider) = provider {
        token["provided_by"] = json!(provider);
    }
    scope["operations"].as_array_mut().unwrap().push(token);
    scope
}

/// The fixture scope with the operations the arm-deployments run's discovery left out, which
/// Azure Resource Manager provides, added to its own operations.
pub(crate) fn scope_with_arm_operations() -> Value {
    let mut scope = fixture("select-scope");
    scope["service"] = json!("Azure Key Vault secrets");
    let own = scope["operations"][0].clone();
    for (name, path) in [
        ("Get cloud metadata", "/metadata/endpoints"),
        ("Subscriptions_Get", "/subscriptions/{subscriptionId}"),
        ("Subscriptions_List", "/subscriptions"),
    ] {
        let mut operation = own.clone();
        operation["name"] = json!(name);
        operation["method"] = json!("GET");
        operation["path"] = json!(path);
        operation["provided_by"] = json!("arm");
        if name == "Get cloud metadata" {
            operation["source"] = json!({
                "location": "https://learn.microsoft.com/azure/azure-resource-manager/management/overview",
                "retrieved_on": "2026-12-12"
            });
        }
        scope["operations"].as_array_mut().unwrap().push(operation);
    }
    scope
}

/// The operation ID that Service Bus's topic-subscription read and Resource Manager's
/// subscription read both publish.
const SHARED: &str = "Subscriptions_Get";

/// Service Bus's topic-subscription read, which this service answers.
const TOPIC_SUBSCRIPTION: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}";

/// Resource Manager's subscription read, which a released client sends to Resource Manager.
const SUBSCRIPTION: &str = "/subscriptions/{subscriptionId}";

/// A Service Bus scope with both operations named [`SHARED`]: the topic-subscription read this
/// service answers, and the subscription read Resource Manager provides.
fn scope_with_shared_name() -> Value {
    let mut scope = fixture("select-scope");
    scope["service"] = json!("Azure Service Bus");
    let mut own = scope["operations"][0].clone();
    own["name"] = json!(SHARED);
    own["method"] = json!("GET");
    own["path"] = json!(TOPIC_SUBSCRIPTION);
    let mut provided = own.clone();
    provided["path"] = json!(SUBSCRIPTION);
    provided["provided_by"] = json!("arm");
    let operations = scope["operations"].as_array_mut().unwrap();
    operations.push(own);
    operations.push(provided);
    scope
}

/// The discovery of that scope: the topic-subscription read in this service's contract, and the
/// subscription read under `external_operations`, provided by Resource Manager.
fn discovery_with_shared_name() -> Value {
    let mut discovery = fixture("discover-behavior");
    discovery["service"] = json!("Azure Service Bus");
    discovery["contract"]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "operation_id": SHARED,
            "method": "GET",
            "path": TOPIC_SUBSCRIPTION,
            "api_version": "2022-09-01",
            "long_running": false,
            "pageable": false,
            "examples": []
        }));
    discovery["external_operations"] = json!([{
        "name": SHARED,
        "method": "GET",
        "path": SUBSCRIPTION,
        "provided_by": "arm",
        "sources": [CALLER]
    }]);
    discovery
}

/// Two scope operations that share an operation ID are told apart by their method and path:
/// discovery's entry for Resource Manager's read leaves it to Resource Manager and claims nothing
/// of the read this service answers, which still needs a scenario.
pub(crate) fn shared_name_joins_external_entry_by_request() {
    let tree = Tree::new("shared-name-request");
    let scope = scope_with_shared_name();
    let discovery = discovery_with_shared_name();
    tree.check("select-scope", &scope).passes("select-scope");
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");

    let inputs = [("select-scope", &scope), ("discover-behavior", &discovery)];
    let scenarios = fixture("write-and-validate-scenarios");
    tree.check_with("write-and-validate-scenarios", &scenarios, &inputs)
        .names(&format!(
            "write-and-validate-scenarios: scope-uncovered: {SHARED}"
        ));
    let mut covered = scenarios;
    scenario(&mut covered, "rg-create-or-update")["covers"]
        .as_array_mut()
        .unwrap()
        .push(json!(SHARED));
    tree.check_with("write-and-validate-scenarios", &covered, &inputs)
        .passes("write-and-validate-scenarios");
}

/// When discovery's entry gives a name two scope operations share, and they give no method and
/// path to tell them apart, as a scope can under contract 1, the check names both operations
/// instead of picking one.
pub(crate) fn shared_name_without_request_is_ambiguous() {
    let tree = Tree::new("shared-name-ambiguous");
    let mut scope = scope_with_shared_name();
    for operation in scope["operations"].as_array_mut().unwrap() {
        if operation["name"] == SHARED {
            let operation = operation.as_object_mut().unwrap();
            operation.remove("method");
            operation.remove("path");
        }
    }
    let discovery = discovery_with_shared_name();
    tree.check_pinned("discover-behavior", &discovery, &[("select-scope", &scope)])
        .names(&format!(
            "discover-behavior: operation-ambiguous: {SHARED}: discovery's entry matches \
             2 scope operations, http {SHARED} answered by this service and http {SHARED} \
             provided by arm"
        ));
}

/// The discovery fixture with the token request recorded as another service's operation.
pub(crate) fn discovery_with_token() -> Value {
    let mut discovery = fixture("discover-behavior");
    discovery["external_operations"] = json!([{
        "name": TOKEN,
        "method": "POST",
        "path": "/{tenant}/oauth2/v2.0/token",
        "provided_by": "Microsoft Entra ID",
        "sources": [CALLER]
    }]);
    discovery
}

/// An operation another service provides is discovered when discovery records it with a
/// released client's source that calls it and the provider select-scope gives, by any of its
/// registered names, under every contract. Discovery fails when the two providers differ.
pub(crate) fn other_service_operation_is_recorded_as_provided() {
    let tree = Tree::new("external-discover");
    let scope = scope_with_token(Some("Microsoft Entra ID"));
    let discovery = discovery_with_token();
    tree.check_with("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");
    tree.check_pinned("discover-behavior", &discovery, &[("select-scope", &scope)])
        .passes("discover-behavior");

    let aliased = scope_with_token(Some("entra"));
    let mut alias = discovery.clone();
    alias["external_operations"][0]["provided_by"] = json!("Microsoft Entra ID authority emulator");
    tree.check_with("discover-behavior", &alias, &[("select-scope", &aliased)])
        .passes("discover-behavior");

    let unprovided = scope_with_token(None);
    tree.check_pinned(
        "discover-behavior",
        &discovery,
        &[("select-scope", &unprovided)],
    )
    .names(&format!("discover-behavior: provider-mismatch: {TOKEN}"));
    let elsewhere = scope_with_token(Some("graph"));
    tree.check_with(
        "discover-behavior",
        &discovery,
        &[("select-scope", &elsewhere)],
    )
    .names(&format!("discover-behavior: provider-mismatch: {TOKEN}"));

    let mut missing = discovery.clone();
    missing
        .as_object_mut()
        .unwrap()
        .remove("external_operations");
    tree.check_with("discover-behavior", &missing, &[("select-scope", &scope)])
        .names(&format!(
            "discover-behavior: operation-undiscovered: {TOKEN}"
        ));

    let mut documented = discovery.clone();
    documented["external_operations"][0]["sources"] = json!([
        "https://learn.microsoft.com/entra/identity-platform/v2-oauth2-client-creds-grant-flow"
    ]);
    tree.check_with(
        "discover-behavior",
        &documented,
        &[("select-scope", &scope)],
    )
    .names(&format!("discover-behavior: external-unsourced: {TOKEN}"));

    let mut own = discovery;
    let service = own["service"].clone();
    own["external_operations"][0]["provided_by"] = service;
    tree.check_with("discover-behavior", &own, &[("select-scope", &scope)])
        .names(&format!("discover-behavior: external-self: {TOKEN}"));
}

/// The scenarios need no scenario for another service's operation and may list it among what a
/// scenario's flow calls, but a scenario that tests only such operations fails. When
/// select-scope and discovery give different providers, the operation needs a scenario.
pub(crate) fn other_service_operation_needs_no_scenario() {
    let tree = Tree::new("external-scenarios");
    let scope = scope_with_token(Some("Microsoft Entra ID"));
    let discovery = discovery_with_token();
    let inputs = [("select-scope", &scope), ("discover-behavior", &discovery)];
    let scenarios = fixture("write-and-validate-scenarios");
    tree.check_with("write-and-validate-scenarios", &scenarios, &inputs)
        .passes("write-and-validate-scenarios");

    for provider in [None, Some("graph")] {
        let unagreed = scope_with_token(provider);
        tree.check_with(
            "write-and-validate-scenarios",
            &scenarios,
            &[
                ("select-scope", &unagreed),
                ("discover-behavior", &discovery),
            ],
        )
        .names(&format!(
            "write-and-validate-scenarios: scope-uncovered: {TOKEN}"
        ));
    }

    let mut calls = scenarios.clone();
    scenario(&mut calls, "rg-create-or-update")["covers"]
        .as_array_mut()
        .unwrap()
        .push(json!(TOKEN));
    tree.check_with("write-and-validate-scenarios", &calls, &inputs)
        .passes("write-and-validate-scenarios");

    let mut only = scenarios;
    scenario(&mut only, "rg-created-vs-existing")["covers"] = json!([TOKEN]);
    tree.check_with("write-and-validate-scenarios", &only, &inputs)
        .names("write-and-validate-scenarios: external-only-scenario: rg-created-vs-existing");
}

/// Discovery's prompt gets the scope's provided operations from `prompts --provided-operations`:
/// exactly the operations that have a `provided_by`, each with the provider's short name however
/// the scope wrote it, and `none` for a scope that has none.
pub(crate) fn provided_operations_are_listed_for_discovery() {
    let tree = Tree::new("provided-list");
    let mut scope = scope_with_token(Some("Microsoft Entra ID"));
    let mut metadata = scope["operations"][0].clone();
    metadata["name"] = json!("Get cloud metadata");
    metadata["provided_by"] = json!("arm");
    scope["operations"].as_array_mut().unwrap().push(metadata);
    let file = tree.write("scope", &scope);
    let listed = tree.prompts(&[
        "--provided-operations",
        "--input",
        "select-scope",
        &file.display().to_string(),
    ]);
    assert_eq!(listed.code, Some(0), "{}", listed.stderr);
    assert_eq!(
        listed.stdout,
        format!("{TOKEN}: provided by entra\nGet cloud metadata: provided by arm\n")
    );

    let own = tree.write("own", &fixture("select-scope"));
    let none = tree.prompts(&[
        "--provided-operations",
        "--input",
        "select-scope",
        &own.display().to_string(),
    ]);
    assert_eq!(none.code, Some(0), "{}", none.stderr);
    assert_eq!(none.stdout, "none\n");
}
