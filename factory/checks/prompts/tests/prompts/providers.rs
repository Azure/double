//! The service that provides an operation this run leaves to another run: each `provided_by` is a
//! service `docs/services/services.yaml` registers, and a request this service itself sends to
//! another service, as a resource server fetching the authority's signing keys, is recorded as a
//! dependency sourced from Microsoft's documentation rather than from a released client.
use crate::{
    external::{CALLER, TOKEN, discovery_with_token, scope_with_token},
    support::{Tree, fixture, scenario},
};
use serde_json::{Value, json};

/// Learn's access-token validation page: a web API validates each token's signature with a key
/// from the `jwks_uri` the authority's discovery document lists.
const VALIDATION: &str =
    "https://learn.microsoft.com/entra/identity-platform/access-tokens#validate-the-signature";

/// The scope's name for the signing keys the service fetches.
const KEYS: &str = "Get the authority's signing keys";

/// The signing-keys request as the validation page writes it.
fn keys(provider: Option<&str>) -> Value {
    let mut keys = json!({
        "name": KEYS,
        "method": "GET",
        "path": "/{tenant}/discovery/v2.0/keys",
        "plane": "identity",
        "api_version": "none",
        "source": { "location": VALIDATION, "retrieved_on": "2026-12-12" }
    });
    if let Some(provider) = provider {
        keys["provided_by"] = json!(provider);
    }
    keys
}

/// The dependency entry discovery records for the signing keys.
fn dependency() -> Value {
    json!({
        "name": KEYS,
        "method": "GET",
        "path": "/{tenant}/discovery/v2.0/keys",
        "provided_by": "entra",
        "purpose": "Validates the signature of the access token each request carries with the key its `kid` header identifies",
        "sources": [VALIDATION]
    })
}

/// A Key Vault secrets scope: reading a secret, and the signing keys the vault itself fetches
/// from Microsoft Entra ID to validate the caller's token. The fixture's clients stand in for
/// the vault's.
fn vault_scope() -> Value {
    let mut scope = fixture("select-scope");
    scope["service"] = json!("Azure Key Vault secrets");
    scope["operations"] = json!([{
        "name": "GetSecret",
        "method": "GET",
        "path": "/secrets/{secret-name}/{secret-version}",
        "plane": "data",
        "api_version": "2025-07-01",
        "source": { "location": "https://learn.microsoft.com/rest/api/keyvault/secrets/get-secret/get-secret", "retrieved_on": "2026-12-12" }
    }, keys(Some("entra"))]);
    scope
}

/// The discovery of that scope, with the signing keys recorded as a dependency.
fn vault_discovery() -> Value {
    let mut discovery = fixture("discover-behavior");
    discovery["service"] = json!("Azure Key Vault secrets");
    discovery["contract"]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "operation_id": "GetSecret",
            "method": "GET",
            "path": "/secrets/{secret-name}/{secret-version}",
            "api_version": "2025-07-01",
            "long_running": false,
            "pageable": false,
            "examples": []
        }));
    discovery["dependencies"] = json!([dependency()]);
    for client in discovery["clients"].as_array_mut().unwrap() {
        for transport in client["transports"].as_array_mut().unwrap() {
            transport["plane"] = json!("data");
        }
    }
    for form in discovery["credential_forms"].as_array_mut().unwrap() {
        form["operations"] = json!(["GetSecret"]);
    }
    discovery
}

/// A request the service itself sends to another service is discovered from the published
/// documentation that says it sends it: the page select-scope cites for the operation, at any
/// anchor. It needs no released client's source, and its provider is a registered service other
/// than this one, under every contract.
pub(crate) fn own_request_to_another_service_is_a_dependency() {
    let tree = Tree::new("dependency-discover");
    let scope = vault_scope();
    let discovery = vault_discovery();
    let inputs = [("select-scope", &scope)];
    tree.check_with("discover-behavior", &discovery, &inputs)
        .passes("discover-behavior");
    tree.check_pinned("discover-behavior", &discovery, &inputs)
        .passes("discover-behavior");

    let mut unrecorded = discovery.clone();
    unrecorded.as_object_mut().unwrap().remove("dependencies");
    tree.check_with("discover-behavior", &unrecorded, &inputs)
        .names(&format!(
            "discover-behavior: operation-undiscovered: {KEYS}"
        ));

    let mut client_cited = discovery.clone();
    client_cited["dependencies"][0]["sources"] = json!([CALLER]);
    tree.check_with("discover-behavior", &client_cited, &inputs)
        .names(&format!("discover-behavior: dependency-unsourced: {KEYS}"));

    let mut elsewhere = discovery.clone();
    elsewhere["dependencies"][0]["sources"] =
        json!(["https://learn.microsoft.com/entra/identity-platform/v2-protocols-oidc"]);
    tree.check_with("discover-behavior", &elsewhere, &inputs)
        .names(&format!("discover-behavior: dependency-untraced: {KEYS}"));

    let mut same_page = discovery.clone();
    same_page["dependencies"][0]["sources"] = json!([
        "https://learn.microsoft.com/entra/identity-platform/v2-protocols-oidc",
        "HTTPS://learn.microsoft.com/entra/identity-platform/access-tokens#payload-claims"
    ]);
    tree.check_with("discover-behavior", &same_page, &inputs)
        .passes("discover-behavior");

    let mut claimed = discovery.clone();
    claimed["dependencies"].as_array_mut().unwrap().push(json!({
        "name": "GetSecret",
        "method": "GET",
        "path": "/secrets/{secret-name}/{secret-version}",
        "provided_by": "graph",
        "purpose": "Reads a secret",
        "sources": ["https://learn.microsoft.com/rest/api/keyvault/secrets/get-secret/get-secret"]
    }));
    tree.check_with("discover-behavior", &claimed, &inputs)
        .names("discover-behavior: provider-mismatch: GetSecret");

    let mut own = discovery;
    own["dependencies"][0]["provided_by"] = json!("key-vault");
    tree.check_with("discover-behavior", &own, &inputs)
        .names(&format!("discover-behavior: dependency-self: {KEYS}"));
}

/// A dependency is the providing service's to implement: this run's scenarios need none for it,
/// may list it beside this service's operations, and can't cover it alone. Without the
/// dependency, or without select-scope's `provided_by` for the same service, it is this
/// service's own operation and needs a scenario.
pub(crate) fn dependency_is_left_to_its_provider() {
    let tree = Tree::new("dependency-scenarios");
    let mut scope = fixture("select-scope");
    scope["operations"]
        .as_array_mut()
        .unwrap()
        .push(keys(Some("entra")));
    let mut discovery = fixture("discover-behavior");
    discovery["dependencies"] = json!([dependency()]);
    let inputs = [("select-scope", &scope), ("discover-behavior", &discovery)];
    let scenarios = fixture("write-and-validate-scenarios");
    tree.check_with("write-and-validate-scenarios", &scenarios, &inputs)
        .passes("write-and-validate-scenarios");

    let mut calls = scenarios.clone();
    scenario(&mut calls, "rg-create-or-update")["covers"]
        .as_array_mut()
        .unwrap()
        .push(json!(KEYS));
    tree.check_with("write-and-validate-scenarios", &calls, &inputs)
        .passes("write-and-validate-scenarios");

    let mut only = scenarios.clone();
    scenario(&mut only, "rg-created-vs-existing")["covers"] = json!([KEYS]);
    tree.check_with("write-and-validate-scenarios", &only, &inputs)
        .names("write-and-validate-scenarios: external-only-scenario: rg-created-vs-existing");

    let plain = fixture("discover-behavior");
    tree.check_with(
        "write-and-validate-scenarios",
        &scenarios,
        &[("select-scope", &scope), ("discover-behavior", &plain)],
    )
    .names(&format!(
        "write-and-validate-scenarios: scope-uncovered: {KEYS}"
    ));

    let mut unprovided = fixture("select-scope");
    unprovided["operations"]
        .as_array_mut()
        .unwrap()
        .push(keys(None));
    tree.check_with(
        "write-and-validate-scenarios",
        &scenarios,
        &[
            ("select-scope", &unprovided),
            ("discover-behavior", &discovery),
        ],
    )
    .names(&format!(
        "write-and-validate-scenarios: scope-uncovered: {KEYS}"
    ));
}

/// Select-scope refuses a `provided_by` that resolves to the service the run builds, by any of
/// its registered names, because discovery can't record that operation as this service's or as
/// another's, and only select-scope can change the label. Another registered provider passes.
pub(crate) fn provider_must_not_be_the_service_under_build() {
    let tree = Tree::new("provider-self");
    for named in ["arm", "Azure Resource Manager", " azure resource manager "] {
        tree.check("select-scope", &scope_with_token(Some(named)))
            .names(&format!("select-scope: provider-self: {TOKEN}"));
    }
    tree.check("select-scope", &scope_with_token(Some("entra")))
        .passes("select-scope");

    let mut vault = vault_scope();
    vault["operations"][1]["provided_by"] = json!("key-vault");
    tree.check("select-scope", &vault)
        .names(&format!("select-scope: provider-self: {KEYS}"));
    tree.check("select-scope", &vault_scope())
        .passes("select-scope");
}

/// Each `provided_by` resolves through the service registry by its short name, its name, or an
/// alias: in the scope, in `external_operations`, and in `dependencies`. Any other name fails.
pub(crate) fn provider_must_be_registered() {
    let tree = Tree::new("provider-registered");
    for named in [
        "entra",
        "Microsoft Entra ID",
        " microsoft entra id authority emulator ",
    ] {
        tree.check("select-scope", &scope_with_token(Some(named)))
            .passes("select-scope");
    }
    tree.check("select-scope", &scope_with_token(Some("Azure AD")))
        .names(&format!(
            "select-scope: provider-unregistered: {TOKEN}: Azure AD"
        ));

    let scope = scope_with_token(Some("entra"));
    let inputs = [("select-scope", &scope)];
    let mut discovery = discovery_with_token();
    discovery["external_operations"][0]["provided_by"] = json!("entra");
    tree.check_with("discover-behavior", &discovery, &inputs)
        .passes("discover-behavior");

    let mut external = discovery.clone();
    external["external_operations"][0]["provided_by"] = json!("Microsoft Graph API");
    tree.check_with("discover-behavior", &external, &inputs)
        .names(&format!(
            "discover-behavior: provider-unregistered: {TOKEN}: Microsoft Graph API"
        ));

    let vault = vault_scope();
    let mut dependent = vault_discovery();
    dependent["dependencies"][0]["provided_by"] = json!("Entra authority");
    tree.check_with("discover-behavior", &dependent, &[("select-scope", &vault)])
        .names(&format!(
            "discover-behavior: provider-unregistered: {KEYS}: Entra authority"
        ));
}
