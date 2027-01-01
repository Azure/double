//! Creates application client secrets with `azure-double tenant application add-password` and its
//! route, which follow Microsoft Graph's
//! [application: addPassword](https://learn.microsoft.com/en-us/graph/api/application-addpassword?view=graph-rest-1.0),
//! and signs in with them at the authority.

use std::ffi::OsStr;

use crate::support::authority;
use crate::support::instance;
use authority::{Answer, form, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OBJECT: &str = "33333333-3333-4333-8333-333333333333";
const APP: &str = "44444444-4444-4444-8444-444444444444";
const MISSING: &str = "99999999-9999-4999-8999-999999999999";

/// An instance whose one application has no credential.
fn start() -> Instance {
    import_application(Instance::start(BIN, &[]))
}

/// Imports the tenant with the application into `server`.
fn import_application(server: Instance) -> Instance {
    let document = json!({
        "organization": {"id": TENANT, "displayName": "Contoso"},
        "applications": [{"id": OBJECT, "appId": APP, "displayName": "daemon"}],
        "servicePrincipals": [{"id": "55555555-5555-4555-8555-555555555555", "appId": APP},
            {"id": "66666666-6666-4666-8666-666666666666",
             "appId": "797f4846-ba00-4fd7-ba43-dac1f8f63013",
             "servicePrincipalNames": ["https://management.azure.com"]}],
    });
    let imported = post(
        &server,
        "/api/management/tenants",
        &json!({"document": document}),
    );
    assert_eq!(imported.status, 200, "{}", imported.body);
    server
}

fn post(server: &Instance, path: &str, body: &Value) -> Answer {
    send(
        server.endpoint("portal"),
        "POST",
        path,
        &body.to_string(),
        &[],
    )
}

fn add_password(server: &Instance, tenant: &str, application: &str, body: &Value) -> Answer {
    let path = format!("/api/management/tenants/{tenant}/applications/{application}/add-password");
    post(server, &path, body)
}

/// The status of a client-credentials token request with `secret`.
fn sign_in(server: &Instance, secret: &str) -> u16 {
    sign_in_as(server, APP, secret)
}

/// [`sign_in`] with `client_id`.
fn sign_in_as(server: &Instance, client_id: &str, secret: &str) -> u16 {
    send(
        server.endpoint("authority"),
        "POST",
        &format!("/{TENANT}/oauth2/v2.0/token"),
        &form(&[
            ("grant_type", "client_credentials"),
            ("client_id", client_id),
            ("client_secret", secret),
            ("scope", "https://management.azure.com/.default"),
        ]),
        &[],
    )
    .status
}

fn text<'a>(credential: &'a Value, name: &str) -> &'a str {
    credential[name]
        .as_str()
        .unwrap_or_else(|| panic!("{name} is text: {credential}"))
}

/// Adds a secret from `body` to the application and returns its passwordCredential.
fn added(server: &Instance, body: &Value) -> Value {
    let added = add_password(server, TENANT, OBJECT, body);
    assert_eq!(added.status, 200, "{}", added.body);
    added.json()
}

/// Stops the service clock at `instant`.
fn set_time(server: &Instance, instant: &str) {
    server.run_json(&["time", "stop"]);
    server.run_json(&["time", "set", "--instant", instant]);
}

/// The tenant document as `tenant show` gives it, and its etag.
fn show(server: &Instance) -> (Value, String) {
    let shown = server.call(
        "GET",
        &format!("/api/management/tenants/{TENANT}"),
        None,
        None,
    );
    assert_eq!(shown.status, 200, "{}", shown.text());
    let shown = shown.json();
    (shown["document"].clone(), text(&shown, "etag").to_owned())
}

/// Imports `document` over the tenant at `etag`.
fn replace(server: &Instance, document: &Value, etag: &str) {
    let replaced = server.call(
        "POST",
        "/api/management/tenants",
        Some(etag),
        Some(&json!({"document": document}).to_string()),
    );
    assert_eq!(replaced.status, 200, "{}", replaced.text());
}

/// A document from an earlier run with the same seed already holds the first `keyId` that seed
/// generates.
#[test]
fn an_added_secret_skips_a_key_id_the_application_already_has() {
    let seeded = || {
        let variables = [("AZURE_DOUBLE_RANDOM_SEED", OsStr::new("42"))];
        Instance::start_with(BIN, &[], &variables)
    };
    let earlier = import_application(seeded());
    let first = added(&earlier, &json!({}));
    let (document, _) = show(&earlier);
    drop(earlier);

    let server = seeded();
    let imported = post(
        &server,
        "/api/management/tenants",
        &json!({"document": document}),
    );
    assert_eq!(imported.status, 200, "{}", imported.body);
    let second = added(&server, &json!({}));

    assert_ne!(text(&second, "keyId"), text(&first, "keyId"));
    assert_eq!(sign_in(&server, text(&second, "secretText")), 200);
}

#[test]
fn an_added_secret_signs_in_and_is_returned_only_once() {
    let server = start();
    let added = add_password(
        &server,
        TENANT,
        OBJECT,
        &json!({"passwordCredential": {"displayName": "ci"}}),
    );
    assert_eq!(added.status, 200, "{}", added.body);
    let first = added.json();
    let secret = text(&first, "secretText");
    assert!((16..=64).contains(&secret.len()), "{first}");
    assert_eq!(text(&first, "hint"), &secret[..3]);
    assert_eq!(text(&first, "displayName"), "ci");
    assert_eq!(first["customKeyIdentifier"], Value::Null);
    assert_eq!(text(&first, "keyId").len(), 36);
    // The default end is two years after the default start, which is now.
    let (start, end) = (text(&first, "startDateTime"), text(&first, "endDateTime"));
    let year: u32 = start[..4].parse().expect("a year");
    assert_eq!(&end[..4], (year + 2).to_string(), "{first}");
    assert_eq!(sign_in(&server, secret), 200);
    assert_eq!(sign_in(&server, &format!("{secret}x")), 401);

    let second = server.run_json(&[
        "tenant",
        "application",
        "add-password",
        "--tenant",
        TENANT,
        "--id",
        OBJECT,
    ]);
    let other = text(&second, "secretText");
    assert_ne!(other, secret);
    assert_ne!(second["keyId"], first["keyId"]);
    assert_eq!(sign_in(&server, other), 200);
    assert_eq!(sign_in(&server, secret), 200);

    let application = format!("/api/management/tenants/{TENANT}/applications/{OBJECT}");
    for path in [
        format!("/api/management/tenants/{TENANT}"),
        application.clone(),
        format!("/api/management/tenants/{TENANT}/applications"),
    ] {
        let read = server.call("GET", &path, None, None);
        assert_eq!(read.status, 200, "{}", read.text());
        let body = String::from_utf8_lossy(&read.body);
        assert!(body.contains(text(&first, "keyId")), "{body}");
        assert!(!body.contains(secret) && !body.contains(other), "{body}");
        assert!(!body.contains("secretText"), "{body}");
    }

    // A change to the application, sent back as it was read, keeps both secrets.
    let read = server.call("GET", &application, None, None).json();
    let mut resource = read["document"].clone();
    resource["displayName"] = json!("renamed");
    let changed = server.call(
        "PUT",
        &application,
        read["etag"].as_str(),
        Some(&json!({"resource": resource}).to_string()),
    );
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(sign_in(&server, secret), 200);
    assert_eq!(sign_in(&server, other), 200);
}

#[test]
fn an_added_secret_counts_only_between_its_dates() {
    let server = start();
    let added = add_password(
        &server,
        TENANT,
        OBJECT,
        &json!({"passwordCredential": {"startDateTime": "2020-01-01T01:00:00+01:00",
            "endDateTime": "2021-01-01T00:00:00Z"}}),
    );
    assert_eq!(added.status, 200, "{}", added.body);
    let added = added.json();
    assert_eq!(text(&added, "startDateTime"), "2020-01-01T00:00:00Z");
    assert_eq!(sign_in(&server, text(&added, "secretText")), 401);
}

#[test]
fn add_password_refuses_what_it_cannot_add() {
    let server = start();
    for (tenant, application, missing) in [
        (MISSING, OBJECT, format!("Tenant {MISSING}")),
        (TENANT, MISSING, format!("Application {MISSING}")),
        // This route takes the object ID only. Graph also accepts applications(appId='...').
        (TENANT, APP, format!("Application {APP}")),
    ] {
        let refused = add_password(&server, tenant, application, &json!({}));
        assert_eq!(refused.status, 404, "{}", refused.body);
        let error = refused.json()["error"].clone();
        assert_eq!(error["code"], "NotFound", "{error}");
        assert!(text(&error, "message").starts_with(&missing), "{error}");
    }
    for credential in [
        json!("ci"),
        json!({"displayName": 1}),
        json!({"endDateTime": "tomorrow"}),
        json!({"secretText": "chosen-by-the-caller"}),
        json!({"displayname": null}),
    ] {
        let refused = add_password(
            &server,
            TENANT,
            OBJECT,
            &json!({"passwordCredential": credential}),
        );
        assert_eq!(refused.status, 400, "{credential}: {}", refused.body);
        assert_eq!(refused.json()["error"]["code"], "InvalidInput");
    }
}

#[test]
fn add_password_refuses_an_id_that_is_not_a_guid() {
    let server = start();
    let refused = add_password(&server, TENANT, "daemon", &json!({}));
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "InvalidInput");
}

#[test]
fn an_added_secret_survives_an_import_that_replaces_the_tenant() {
    let server = start();
    let credential = added(&server, &json!({}));
    let (mut document, etag) = show(&server);
    document["applications"][0]["displayName"] = json!("replaced");
    replace(&server, &document, &etag);
    assert_eq!(sign_in(&server, text(&credential, "secretText")), 200);
}

#[test]
fn an_added_secret_survives_a_change_of_the_applications_app_id() {
    const NEW_APP: &str = "77777777-7777-4777-8777-777777777777";
    let server = start();
    let credential = added(&server, &json!({}));
    let secret = text(&credential, "secretText");
    let (mut document, etag) = show(&server);
    document["applications"][0]["appId"] = json!(NEW_APP);
    for principal in document["servicePrincipals"]
        .as_array_mut()
        .expect("service principals")
    {
        if principal["appId"] == APP {
            principal["appId"] = json!(NEW_APP);
        }
    }
    replace(&server, &document, &etag);
    assert_eq!(sign_in_as(&server, NEW_APP, secret), 200);
    assert_ne!(sign_in(&server, secret), 200);
}

#[test]
fn an_added_secret_stops_signing_in_when_a_change_removes_its_credential() {
    let server = start();
    let (removed, kept) = (added(&server, &json!({})), added(&server, &json!({})));
    let application = format!("/api/management/tenants/{TENANT}/applications/{OBJECT}");
    let read = server.call("GET", &application, None, None).json();
    let mut resource = read["document"].clone();
    resource["passwordCredentials"]
        .as_array_mut()
        .expect("credentials")
        .retain(|credential| credential["keyId"] != removed["keyId"]);
    let changed = server.call(
        "PUT",
        &application,
        read["etag"].as_str(),
        Some(&json!({"resource": resource}).to_string()),
    );
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(sign_in(&server, text(&removed, "secretText")), 401);
    assert_eq!(sign_in(&server, text(&kept, "secretText")), 200);
}

#[test]
fn an_added_secret_is_refused_before_it_starts() {
    let server = start();
    let credential = added(
        &server,
        &json!({"passwordCredential": {"startDateTime": "2099-01-01T00:00:00Z"}}),
    );
    let secret = text(&credential, "secretText");
    assert_eq!(sign_in(&server, secret), 401);
    set_time(&server, "2099-01-01T00:00:00Z");
    assert_eq!(sign_in(&server, secret), 200);
}

#[test]
fn an_added_secret_starts_at_the_service_time() {
    let server = start();
    set_time(&server, "2030-01-02T03:04:05Z");
    let credential = added(&server, &json!({}));
    assert_eq!(text(&credential, "startDateTime"), "2030-01-02T03:04:05Z");
    assert_eq!(text(&credential, "endDateTime"), "2032-01-02T03:04:05Z");
}

#[test]
fn a_secret_that_starts_on_february_29_ends_on_february_28() {
    let server = start();
    let credential = added(
        &server,
        &json!({"passwordCredential": {"startDateTime": "2028-02-29T12:00:00Z"}}),
    );
    assert_eq!(text(&credential, "endDateTime"), "2030-02-28T12:00:00Z");
}
