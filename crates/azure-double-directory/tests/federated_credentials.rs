//! Imports an application's federated identity credentials, in the Microsoft Graph v1.0
//! federatedIdentityCredential shape, and checks the rules Microsoft Learn publishes for them:
//! <https://learn.microsoft.com/en-us/graph/api/resources/federatedidentitycredential?view=graph-rest-1.0>
//! and <https://learn.microsoft.com/en-us/entra/workload-id/workload-identity-federation-considerations>.

use std::fs;
use std::path::Path;

use azure_double_directory::Directory;
use serde_json::{Map, Value, json};

const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const CLIENT_APP_ID: &str = "b3c8a1a1-2c5b-48a4-9964-acb43a12405f";
const MAIN: &str = "5f0d2a8e-3c1b-4e7a-9b6d-2a4c8e1f3b70";
const PULL: &str = "c41e7b92-6d3a-4f85-a0c9-7e2b5d1f8a46";
const ISSUER: &str = "https://token.actions.githubusercontent.com";
const AT: &str = "applications[0].federatedIdentityCredentials";

fn seed() -> Map<String, Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/seed/contoso.json");
    let text = fs::read_to_string(path).expect("the seed is readable");
    serde_json::from_str(&text).expect("the seed is a JSON object")
}

fn credential(id: &str, name: &str, subject: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "issuer": ISSUER,
        "subject": subject,
        "audiences": ["api://AzureADTokenExchange"],
        "description": "Deploys the portal."
    })
}

fn two() -> Value {
    json!([
        credential(
            MAIN,
            "portal-main",
            "repo:contoso/portal:ref:refs/heads/main"
        ),
        credential(PULL, "portal_pr", "repo:contoso/portal:pull_request"),
    ])
}

fn with(credentials: Value) -> Map<String, Value> {
    let mut document = seed();
    document["applications"][0]["federatedIdentityCredentials"] = credentials;
    document
}

/// Graph v1.0 lists federatedIdentityCredentials as a relationship of the application, read from
/// `/applications/{id}/federatedIdentityCredentials`, so the application's own Graph form never
/// holds them. The tenant document keeps them, so `tenant show` imports the same tenant.
#[test]
fn federated_credentials_stay_in_the_document_and_out_of_the_application() {
    let mut credentials = two();
    credentials[0]["id"] = json!(MAIN.to_ascii_uppercase());
    let directory = Directory::new();
    let tenant = directory
        .import(&with(credentials), None)
        .expect("the credentials import");
    let application = tenant
        .application_by_app_id(CLIENT_APP_ID)
        .expect("the application exists");

    assert_eq!(
        application.document()["federatedIdentityCredentials"],
        two()
    );
    assert!(
        application
            .graph()
            .get("federatedIdentityCredentials")
            .is_none(),
        "{:?}",
        application.graph()
    );

    let document = tenant.document();
    let again = Directory::new()
        .import(&document, None)
        .expect("the export imports");
    assert_eq!(again.document(), document);
    assert_eq!(
        directory.tenant(TENANT).map(|t| t.document()),
        Some(document)
    );
}

#[test]
fn an_application_may_have_twenty_and_a_name_may_have_120_characters() {
    let mut credentials = many(20);
    credentials[0]["name"] = json!(format!("a{}", "-".repeat(119)));
    credentials[1]["name"] = json!("A_1");
    credentials[2]
        .as_object_mut()
        .expect("an object")
        .remove("description");
    credentials[3]["description"] = json!("");
    credentials[4]["description"] = json!("x".repeat(600));
    Directory::new()
        .import(&with(credentials), None)
        .expect("20 credentials import");
}

fn many(count: usize) -> Value {
    Value::Array(
        (0..count)
            .map(|index| {
                credential(
                    &format!("00000000-0000-4000-8000-{index:012}"),
                    &format!("deploy-{index}"),
                    &format!("repo:contoso/portal:environment:stage-{index}"),
                )
            })
            .collect(),
    )
}

/// The two credentials with one property changed.
fn set(index: usize, property: &str, value: Value) -> Value {
    let mut credentials = two();
    credentials[index][property] = value;
    credentials
}

/// The two credentials with one property left out.
fn unset(index: usize, property: &str) -> Value {
    let mut credentials = two();
    credentials[index]
        .as_object_mut()
        .expect("an object")
        .remove(property);
    credentials
}

fn long(count: usize) -> Value {
    json!("x".repeat(count))
}

/// Each change to the two credentials, and the start of the message that refuses it.
fn refusals() -> Vec<(Value, String)> {
    let mut refusals = list_and_id_refusals();
    refusals.extend(name_refusals());
    refusals.extend(other_field_refusals());
    refusals
}

fn list_and_id_refusals() -> Vec<(Value, String)> {
    vec![
        (
            json!({}),
            format!("{AT} needs to be an array of Graph federatedIdentityCredential objects."),
        ),
        (
            many(21),
            format!("{AT} has 21 credentials. An application has at most 20."),
        ),
        (
            json!(["portal-main"]),
            format!("{AT}[0] needs to be a Graph federatedIdentityCredential object"),
        ),
        (unset(0, "id"), format!("{AT}[0] needs id: a GUID")),
        (
            set(0, "id", json!("portal")),
            format!("{AT}[0].id is \"portal\", which isn't a GUID."),
        ),
        (
            set(1, "id", json!(MAIN)),
            format!("{AT}[1].id is {MAIN}, which {AT}[0] already has."),
        ),
    ]
}

fn name_refusals() -> Vec<(Value, String)> {
    let url_friendly = "which isn't URL friendly. A name starts with a letter or a digit, and holds only letters, digits, hyphens (-), and underscores (_).";
    vec![
        (unset(0, "name"), format!("{AT}[0] needs name")),
        (
            set(0, "name", json!(7)),
            format!("{AT}[0].name needs to be text."),
        ),
        (
            set(0, "name", json!("ab")),
            format!("{AT}[0].name is \"ab\", which has 2 characters. A name has 3 to 120."),
        ),
        (
            set(0, "name", json!(format!("a{}", "b".repeat(120)))),
            format!("{AT}[0].name has 121 characters. A name has 3 to 120."),
        ),
        (
            set(0, "name", json!("-portal")),
            format!("{AT}[0].name is \"-portal\", {url_friendly}"),
        ),
        (
            set(0, "name", json!("portal main")),
            format!("{AT}[0].name is \"portal main\", {url_friendly}"),
        ),
        (
            set(1, "name", json!("portal-main")),
            format!("{AT}[1].name is \"portal-main\", which {AT}[0] already has."),
        ),
    ]
}

fn other_field_refusals() -> Vec<(Value, String)> {
    vec![
        (unset(0, "issuer"), format!("{AT}[0] needs issuer")),
        (
            set(0, "issuer", json!(7)),
            format!("{AT}[0].issuer needs to be text."),
        ),
        (
            set(0, "issuer", long(601)),
            format!("{AT}[0].issuer has 601 characters. It has at most 600."),
        ),
        (unset(1, "subject"), format!("{AT}[1] needs subject")),
        (
            set(1, "subject", json!("")),
            format!("{AT}[1].subject is empty."),
        ),
        (
            set(
                1,
                "subject",
                json!("repo:contoso/portal:ref:refs/heads/main"),
            ),
            format!(
                "{AT}[1] has the issuer and subject of {AT}[0]. Each issuer and subject pair is unique within the application."
            ),
        ),
        (unset(0, "audiences"), format!("{AT}[0] needs audiences")),
        (
            set(0, "audiences", json!("api://AzureADTokenExchange")),
            format!(
                "{AT}[0].audiences needs to be an array with one audience, such as [\"api://AzureADTokenExchange\"]."
            ),
        ),
        (
            set(
                0,
                "audiences",
                json!(["api://AzureADTokenExchange", "api://other"]),
            ),
            format!("{AT}[0].audiences has 2 values. It needs exactly one"),
        ),
        (
            set(0, "audiences", json!([long(601)])),
            format!("{AT}[0].audiences[0] has 601 characters. It has at most 600."),
        ),
        (
            set(0, "description", long(601)),
            format!("{AT}[0].description has 601 characters. It has at most 600."),
        ),
    ]
}

#[test]
fn a_bad_federated_credential_is_refused_with_the_field_and_the_fix() {
    for (credentials, expected) in refusals() {
        let directory = Directory::new();
        let error = directory
            .import(&with(credentials), None)
            .expect_err(&expected);
        assert_eq!(
            (error.status.as_u16(), error.code),
            (400, "InvalidInput"),
            "{expected}: {error}"
        );
        assert!(
            error.message.starts_with(&expected),
            "\n  got {}\n want {expected}",
            error.message
        );
        assert!(directory.tenant(TENANT).is_none(), "{expected}");
    }
}

/// `tenant resource set` checks a changed application by the same rules.
#[test]
fn setting_one_application_checks_its_federated_credentials() {
    let directory = Directory::new();
    let tenant = directory.import(&with(two()), None).expect("imports");
    let application = tenant
        .application_by_app_id(CLIENT_APP_ID)
        .expect("the application exists");
    let mut changed = application.document().clone();
    changed["federatedIdentityCredentials"][1]["name"] = json!("portal-main");
    let error = directory
        .set_resource(
            TENANT,
            azure_double_directory::Collection::Applications,
            application.id(),
            &changed,
            Some(application.version()),
        )
        .expect_err("the name is taken");
    assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
    assert!(
        error
            .message
            .contains("federatedIdentityCredentials[1].name"),
        "{}",
        error.message
    );
}
