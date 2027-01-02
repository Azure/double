//! Keeps Azure role assignments in a tenant of a running `azure-double start`: the commands set,
//! list, show, and delete them in Azure Resource Manager's shape, and refuse what Azure refuses.

use serde_json::{Value, json};

use crate::support::instance::{Instance, stderr};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const RILEY: &str = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
const SUBSCRIPTION: &str = "f0c2d8a4-6c1e-4a52-9a43-2a4b0d1c7e01";
const READER: &str = "acdd72a7-3385-48ef-bd42-f606fba81ae7";
const FIRST: &str = "0a1b2c3d-0000-4000-8000-000000000001";
const SECOND: &str = "0a1b2c3d-0000-4000-8000-000000000002";

/// Starts an instance with the seed tenant and one subscription in it.
fn start() -> Instance {
    let server = Instance::start(BIN, &[]);
    let seed = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../azure-double-directory/tests/seed/contoso.json"
    ))
    .expect("the seed is readable");
    let mut document: Value = serde_json::from_str(&seed).expect("JSON");
    document["subscriptions"] =
        json!([{"subscriptionId": SUBSCRIPTION, "displayName": "Synthetic Subscription"}]);
    let imported = server.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&json!({ "document": document }).to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    server
}

/// The path of the role assignment `name` in the management API.
fn at(name: &str) -> String {
    format!("/api/management/tenants/{TENANT}/roleAssignments/{name}")
}

/// A `PUT` body that gives Riley the role `role` on the resource group `contoso-rg`.
fn body(role: &str) -> String {
    json!({"resource": {"properties": {
        "roleDefinitionId": format!("/providers/Microsoft.Authorization/roleDefinitions/{role}"),
        "principalId": RILEY,
        "scope": format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/contoso-rg"),
    }}})
    .to_string()
}

/// Runs a `tenant resource` command on the role assignments and returns the JSON it prints.
#[track_caller]
fn run(server: &Instance, command: &str, arguments: &[&str]) -> Value {
    let mut line = vec!["tenant", "resource", command, "--tenant", TENANT];
    line.extend(["--collection", "roleAssignments", "--output", "json"]);
    line.extend(arguments);
    let output = server.run(&line);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    serde_json::from_slice(&output.stdout).expect("JSON")
}

#[test]
fn a_role_assignment_reads_back_as_resource_manager_returns_it() {
    let server = start();
    let set = server.call("PUT", &at(FIRST), None, Some(&body(READER)));
    assert_eq!(set.status, 200, "{}", set.text());

    let subscription = format!("/subscriptions/{SUBSCRIPTION}");
    let scope = format!("{subscription}/resourceGroups/contoso-rg");
    let expected = json!({
        "id": format!("{scope}/providers/Microsoft.Authorization/roleAssignments/{FIRST}"),
        "name": FIRST,
        "type": "Microsoft.Authorization/roleAssignments",
        "properties": {
            "roleDefinitionId": format!("{subscription}/providers/Microsoft.Authorization/roleDefinitions/{READER}"),
            "principalId": RILEY,
            "principalType": "User",
            "scope": scope,
            "condition": null,
            "conditionVersion": null,
            "createdBy": null,
            "createdOn": null,
            "updatedBy": null,
            "updatedOn": null,
            "delegatedManagedIdentityResourceId": null,
            "description": null,
        },
    });
    let shown = run(&server, "show", &["--id", FIRST]);
    assert_eq!(shown["resource"], expected);
    let listed = run(&server, "list", &[]);
    assert_eq!(listed[0]["id"], FIRST, "{listed}");
    assert_eq!(listed.as_array().map(Vec::len), Some(1));

    // The tenant imports again as it was shown, into an instance that doesn't have it.
    let path = format!("/api/management/tenants/{TENANT}");
    let tenant = server.call("GET", &path, None, None).json();
    assert_eq!(tenant["document"]["roleAssignments"], json!([expected]));
    let other = Instance::start(BIN, &[]);
    let imported = other.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&json!({ "document": tenant["document"] }).to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    let again = other.call("GET", &path, None, None).json();
    assert_eq!(again["document"], tenant["document"]);
}

#[test]
fn a_second_or_unknown_role_assignment_is_refused() {
    let server = start();
    let set = server.call("PUT", &at(FIRST), None, Some(&body(READER)));
    assert_eq!(set.status, 200, "{}", set.text());
    for (role, reason) in [
        (READER, "as roleAssignments[0] already does.".to_owned()),
        (
            SECOND,
            format!("names role {SECOND}, which isn't an Azure built-in role."),
        ),
    ] {
        let refused = server.call("PUT", &at(SECOND), None, Some(&body(role)));
        assert_eq!(refused.status, 400, "{}", refused.text());
        assert_eq!(refused.json()["error"]["code"], "InvalidInput");
        let message = refused.json()["error"]["message"].to_string();
        assert!(message.contains(&reason), "{message}");
    }
}

#[test]
fn a_principal_and_a_subscription_stay_while_an_assignment_names_them() {
    let server = start();
    let set = server.call("PUT", &at(FIRST), None, Some(&body(READER)));
    assert_eq!(set.status, 200, "{}", set.text());
    for (path, reason) in [
        (
            format!("users/{RILEY}"),
            format!("role assignment {FIRST} gives it an Azure role"),
        ),
        (
            format!("subscriptions/{SUBSCRIPTION}"),
            format!("role assignment {FIRST} is at a scope in it"),
        ),
    ] {
        let path = format!("/api/management/tenants/{TENANT}/{path}");
        let etag = server.call("GET", &path, None, None).json()["etag"].clone();
        let refused = server.call("DELETE", &path, etag.as_str(), Some("{}"));
        assert_eq!(refused.status, 409, "{}", refused.text());
        assert_eq!(refused.json()["error"]["code"], "InUse");
        let message = refused.json()["error"]["message"].to_string();
        assert!(message.contains(&reason), "{message}");
    }
    let etag = run(&server, "show", &["--id", FIRST])["etag"].clone();
    let etag = etag.as_str().expect("an etag");
    let deleted = server.call("DELETE", &at(FIRST), Some(etag), Some("{}"));
    assert_eq!(deleted.status, 204, "{}", deleted.text());
    assert_eq!(run(&server, "list", &[]), json!([]));
}
