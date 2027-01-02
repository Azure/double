//! Changes tenants through the management API of a running `azure-double start`, and checks what
//! the directory refuses: each refusal names what is wrong and leaves the tenant as it was.

use serde_json::{Value, json};

use crate::support::instance::{Answer, Instance, stderr};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const SEED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../azure-double-directory/tests/seed/contoso.json"
);
const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const RILEY: &str = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
const MISSING: &str = "5c1e7f20-9a3b-4e6d-8f12-7b4c0d9e2a61";

fn start() -> Instance {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&["tenant", "import", "--document", SEED]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    server
}

/// Sends a request for `path`, below the tenants. A `PUT` sends a resource that names no id, and a
/// `DELETE` sends the empty JSON object that a change without input needs.
fn call(server: &Instance, method: &str, path: &str, if_match: Option<&str>) -> Answer {
    let body = json!({"resource":{"displayName":"Changed"}}).to_string();
    let body = match method {
        "PUT" => Some(body.as_str()),
        "DELETE" => Some("{}"),
        _ => None,
    };
    let path = format!("/api/management/tenants/{path}");
    server.call(method, &path, if_match, body)
}

/// Reads what the directory holds at `path`, with its version as an `ETag`.
fn show(server: &Instance, path: &str) -> (Value, String) {
    let shown = call(server, "GET", path, None);
    assert_eq!(shown.status, 200, "{}", shown.text());
    let etag = shown.header("etag").expect("an ETag").to_owned();
    (shown.json(), etag)
}

#[track_caller]
fn refused(answer: &Answer, status: u16, code: &str, message: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    let error = &answer.json()["error"];
    assert_eq!(error["code"], code);
    assert_eq!(error["message"], message);
}

fn no_tenant() -> String {
    format!(
        "Tenant {MISSING} doesn't exist. Run 'azure-double tenant list' to see the tenants, or create it with 'azure-double tenant import --document <file>'."
    )
}

#[test]
fn a_resource_id_that_cannot_name_a_resource_is_refused() {
    let server = start();
    let before = show(&server, TENANT);
    for (collection, singular) in [
        ("organization", "organization"),
        ("users", "user"),
        ("groups", "group"),
        ("applications", "application"),
        ("servicePrincipals", "service principal"),
        ("subscriptions", "subscription"),
        ("roleAssignments", "role assignment"),
    ] {
        let message = format!(
            "'riley' isn't a GUID, so it isn't the id of any {singular}. Run 'azure-double tenant resource list --tenant <tenant> --collection {collection}' to see the ids."
        );
        for method in ["GET", "PUT", "DELETE"] {
            let answer = call(
                &server,
                method,
                &format!("{TENANT}/{collection}/riley"),
                None,
            );
            refused(&answer, 400, "InvalidInput", &message);
        }
    }
    for (collection, singular) in [
        ("appRoleAssignments", "app role assignment"),
        ("oauth2PermissionGrants", "delegated permission grant"),
    ] {
        let message = format!("'a/b' isn't a valid {singular} id. An id is text without '/'.");
        for method in ["GET", "PUT", "DELETE"] {
            let answer = call(
                &server,
                method,
                &format!("{TENANT}/{collection}/a%2Fb"),
                None,
            );
            refused(&answer, 400, "InvalidInput", &message);
        }
    }
    assert_eq!(show(&server, TENANT), before);
}

/// The organization is the tenant itself: it changes at its own version, but it can't get another
/// id, and it can't be deleted without its tenant.
#[test]
fn the_organization_changes_only_as_its_tenant() {
    let server = start();
    let before = show(&server, TENANT);
    let organization = format!("{TENANT}/organization/{TENANT}");
    let (shown, etag) = show(&server, &organization);

    let other = call(
        &server,
        "PUT",
        &format!("{TENANT}/organization/{MISSING}"),
        None,
    );
    let message = format!(
        "The organization's id is the tenant's id, {TENANT}. To change the organization, use that id."
    );
    refused(&other, 400, "InvalidInput", &message);
    let deleted = call(&server, "DELETE", &organization, Some(&etag));
    let message = format!(
        "The organization is the tenant itself, so it can't be deleted on its own. To delete the whole tenant, run 'azure-double tenant delete --tenant {TENANT} --if-match <etag>'."
    );
    refused(&deleted, 400, "InvalidInput", &message);
    assert_eq!(show(&server, TENANT), before);

    let mut document = shown["document"].clone();
    document["displayName"] = json!("Contoso Renamed");
    let body = json!({ "resource": document }).to_string();
    let path = format!("/api/management/tenants/{organization}");
    let changed = server.call("PUT", &path, Some(&etag), Some(&body));
    assert_eq!(changed.status, 200, "{}", changed.text());
    let (tenant, _) = show(&server, TENANT);
    assert_eq!(tenant["displayName"], "Contoso Renamed");
    let mut expected = before.0["document"].clone();
    expected["organization"]["displayName"] = json!("Contoso Renamed");
    assert_eq!(tenant["document"], expected);
}

#[test]
fn a_change_to_what_the_directory_lacks_is_refused() {
    let server = start();
    let before = show(&server, TENANT);
    let message = format!(
        "User {MISSING} doesn't exist in tenant {TENANT}. Run 'azure-double tenant resource list --tenant {TENANT} --collection users' to see the users."
    );
    let user = format!("{TENANT}/users/{MISSING}");
    for if_match in [None, Some("\"1\"")] {
        refused(
            &call(&server, "DELETE", &user, if_match),
            404,
            "NotFound",
            &message,
        );
        for (method, path) in [
            ("DELETE", MISSING.to_owned()),
            ("DELETE", format!("{MISSING}/users/{RILEY}")),
            ("PUT", format!("{MISSING}/users/{RILEY}")),
        ] {
            let answer = call(&server, method, &path, if_match);
            refused(&answer, 404, "NotFound", &no_tenant());
        }
    }
    let answer = call(&server, "GET", MISSING, None);
    refused(&answer, 404, "NotFound", &no_tenant());
    assert_eq!(show(&server, TENANT), before);
}

/// Deleting a user or a whole tenant needs the version it has.
#[test]
fn a_delete_needs_the_current_version() {
    let server = start();
    let before = show(&server, TENANT);
    for (path, target) in [
        (format!("{TENANT}/users/{RILEY}"), format!("User {RILEY}")),
        (TENANT.to_owned(), format!("Tenant {TENANT}")),
    ] {
        let (_, etag) = show(&server, &path);
        let version: u64 = etag.trim_matches('"').parse().expect("a number");
        let message = format!(
            "{target} already exists, at version {version}. To change it, send the version you read: If-Match: \"{version}\" (--if-match {version}). The check stops you from overwriting a change someone else made."
        );
        refused(
            &call(&server, "DELETE", &path, None),
            428,
            "VersionRequired",
            &message,
        );
        let stale = version + 1;
        let message = format!(
            "{target} is at version {version}, not version {stale}, so it changed after you read it. Read it again, then retry with If-Match: \"{version}\" (--if-match {version})."
        );
        let answer = call(&server, "DELETE", &path, Some(&format!("\"{stale}\"")));
        refused(&answer, 412, "PreconditionFailed", &message);
        assert_eq!(show(&server, TENANT), before);
    }

    let (_, etag) = show(&server, TENANT);
    let deleted = call(&server, "DELETE", TENANT, Some(&etag));
    assert_eq!(deleted.status, 204, "{}", deleted.text());
    assert_eq!(call(&server, "GET", TENANT, None).status, 404);
}
