//! Imports Azure subscriptions with a tenant and checks what the store keeps: each one in the
//! shape of ARM's published Subscription model (`Microsoft.Resources` 2022-12-01), keyed by its
//! `subscriptionId`, and owned by the one tenant whose document lists it.

use std::fs;
use std::path::Path;

use azure_double_directory::{Collection, Directory};
use serde_json::{Map, Value, json};

const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const OTHER_TENANT: &str = "784a16c7-f35a-4302-aea4-6f8c3619f42c";
const SUBSCRIPTION: &str = "3f2b8c1e-5a47-4d0b-9c6e-2a8f71d4e905";

fn seed() -> Map<String, Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/seed/contoso.json");
    let text = fs::read_to_string(path).expect("the seed is readable");
    serde_json::from_str(&text).expect("the seed is a JSON object")
}

fn subscriptions() -> Collection {
    Collection::from_name("subscriptions").expect("subscriptions is a collection")
}

fn with_subscriptions(subscriptions: Value) -> Map<String, Value> {
    let mut document = seed();
    document.insert("subscriptions".to_owned(), subscriptions);
    document
}

/// A subscription that gives only its `subscriptionId` reads back with the `id`, `tenantId`, and
/// `state` that ARM always returns, and with nothing the document didn't give.
#[test]
fn a_subscription_reads_back_in_the_arm_shape() {
    let directory = Directory::new();
    let document = with_subscriptions(json!([{
        "subscriptionId": SUBSCRIPTION.to_ascii_uppercase(),
        "displayName": "Contoso Harness Subscription"
    }]));
    let tenant = directory
        .import(&document, None)
        .expect("the document imports");
    let subscription = tenant
        .resource(subscriptions(), &SUBSCRIPTION.to_ascii_uppercase())
        .expect("the subscription is in its tenant");
    assert_eq!(subscription.id(), SUBSCRIPTION);
    assert_eq!(subscription.display_name(), "Contoso Harness Subscription");
    let expected = json!({
        "id": format!("/subscriptions/{SUBSCRIPTION}"),
        "subscriptionId": SUBSCRIPTION,
        "displayName": "Contoso Harness Subscription",
        "tenantId": TENANT,
        "state": "Enabled"
    });
    assert_eq!(Value::Object(subscription.graph().clone()), expected);
    assert_eq!(Value::Object(subscription.document().clone()), expected);

    // The whole tenant reads back as a document that imports the same.
    let shown = tenant.document();
    assert_eq!(shown["subscriptions"], json!([expected]));
    let again = Directory::new()
        .import(&shown, None)
        .expect("the export imports");
    assert_eq!(again.document(), shown);
}

/// Every property of the model keeps the value the document gives, in the case it gives, except
/// the GUIDs, which read back in lowercase as ARM returns them.
#[test]
fn every_property_of_the_model_is_kept() {
    let given = json!({
        "id": format!("/subscriptions/{}", SUBSCRIPTION.to_ascii_uppercase()),
        "subscriptionId": SUBSCRIPTION,
        "displayName": "Contoso Harness Subscription",
        "state": "PastDue",
        "tenantId": TENANT.to_ascii_uppercase(),
        "subscriptionPolicies": {
            "locationPlacementId": "Internal_2014-09-01",
            "quotaId": "Internal_2014-09-01",
            "spendingLimit": "Off"
        },
        "authorizationSource": "RoleBased",
        "managedByTenants": [{ "tenantId": OTHER_TENANT.to_ascii_uppercase() }],
        "tags": { "tagKey1": "tagValue1" }
    });
    let directory = Directory::new();
    let tenant = directory
        .import(&with_subscriptions(json!([given])), None)
        .expect("the document imports");
    let subscription = tenant
        .resource(subscriptions(), SUBSCRIPTION)
        .expect("the subscription exists");
    let mut expected = given.clone();
    expected["id"] = json!(format!("/subscriptions/{SUBSCRIPTION}"));
    expected["tenantId"] = json!(TENANT);
    expected["managedByTenants"] = json!([{ "tenantId": OTHER_TENANT }]);
    assert_eq!(Value::Object(subscription.graph().clone()), expected);
}

/// A subscription belongs to one tenant: a second tenant that lists the same `subscriptionId` is
/// refused, the way the import refuses any other document problem.
#[test]
fn a_subscription_id_names_one_subscription_in_the_whole_directory() {
    let directory = Directory::new();
    directory
        .import(
            &with_subscriptions(json!([{ "subscriptionId": SUBSCRIPTION }])),
            None,
        )
        .expect("the first tenant imports");
    let other = json!({
        "organization": { "id": OTHER_TENANT },
        "subscriptions": [
            { "subscriptionId": "5c1e7f20-9a3b-4e6d-8f12-7b4c0d9e2a61" },
            { "subscriptionId": SUBSCRIPTION.to_ascii_uppercase() }
        ]
    });
    let error = directory
        .import(other.as_object().expect("an object"), None)
        .expect_err("the subscription is the first tenant's");
    assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
    assert_eq!(
        error.message,
        format!(
            "subscriptions[1].subscriptionId is {SUBSCRIPTION}, which tenant {TENANT} already has. A subscription belongs to one tenant: remove it from that tenant first, or give this one another subscriptionId."
        )
    );
    assert!(directory.tenant(OTHER_TENANT).is_none());

    // A tenant may import its own subscriptions again.
    let version = directory.version(TENANT).expect("the tenant has a version");
    directory
        .import(
            &with_subscriptions(json!([{ "subscriptionId": SUBSCRIPTION }])),
            Some(version),
        )
        .expect("the same tenant replaces itself");
}

/// One subscription changes on its own, like any other resource: the path names its
/// `subscriptionId`, and a change needs the version it read.
#[test]
fn one_subscription_is_set_and_deleted_at_its_version() {
    let directory = Directory::new();
    directory.import(&seed(), None).expect("the seed imports");
    let created = directory
        .set_resource(
            TENANT,
            subscriptions(),
            &SUBSCRIPTION.to_ascii_uppercase(),
            json!({ "displayName": "Harness", "state": "Warned" })
                .as_object()
                .expect("an object"),
            None,
        )
        .expect("a new subscription needs no version");
    assert_eq!(created.id(), SUBSCRIPTION);
    assert_eq!(
        created.graph()["id"],
        format!("/subscriptions/{SUBSCRIPTION}")
    );
    assert_eq!(created.graph()["subscriptionId"], SUBSCRIPTION);
    assert_eq!(created.graph()["tenantId"], TENANT);
    assert_eq!(created.graph()["state"], "Warned");

    let mismatch = directory
        .set_resource(
            TENANT,
            subscriptions(),
            SUBSCRIPTION,
            json!({ "subscriptionId": OTHER_TENANT })
                .as_object()
                .expect("an object"),
            Some(created.version()),
        )
        .expect_err("the body names another subscription");
    assert_eq!(mismatch.code, "InvalidInput");
    assert!(
        mismatch.message.starts_with(&format!(
            "The resource's subscriptionId is \"{OTHER_TENANT}\", but the path names {SUBSCRIPTION}."
        )),
        "{}",
        mismatch.message
    );

    let mut renamed = created.document().clone();
    renamed["displayName"] = json!("Harness Renamed");
    let updated = directory
        .set_resource(
            TENANT,
            subscriptions(),
            SUBSCRIPTION,
            &renamed,
            Some(created.version()),
        )
        .expect("the version matches");
    assert_eq!(updated.display_name(), "Harness Renamed");
    let tenant = directory.tenant(TENANT).expect("the tenant exists");
    assert_eq!(tenant.resources(subscriptions()).count(), 1);

    let stale = directory
        .delete_resource(
            TENANT,
            subscriptions(),
            SUBSCRIPTION,
            Some(created.version()),
        )
        .expect_err("stale");
    assert_eq!(stale.code, "PreconditionFailed");
    directory
        .delete_resource(
            TENANT,
            subscriptions(),
            SUBSCRIPTION,
            Some(updated.version()),
        )
        .expect("the version matches");
    let tenant = directory.tenant(TENANT).expect("the tenant exists");
    assert_eq!(tenant.resources(subscriptions()).count(), 0);

    let error = directory
        .set_resource(TENANT, subscriptions(), "not-a-guid", &Map::new(), None)
        .expect_err("a subscription id is a GUID");
    assert_eq!(error.code, "InvalidInput");
}

/// A subscription another tenant already has can't be added one at a time either.
#[test]
fn set_refuses_a_subscription_another_tenant_has() {
    let directory = Directory::new();
    directory
        .import(
            &with_subscriptions(json!([{ "subscriptionId": SUBSCRIPTION }])),
            None,
        )
        .expect("the first tenant imports");
    let other = json!({ "organization": { "id": OTHER_TENANT } });
    directory
        .import(other.as_object().expect("an object"), None)
        .expect("the second tenant imports");
    let error = directory
        .set_resource(
            OTHER_TENANT,
            subscriptions(),
            SUBSCRIPTION,
            &Map::new(),
            None,
        )
        .expect_err("the subscription is the first tenant's");
    assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
    assert!(
        error
            .message
            .contains(&format!("which tenant {TENANT} already has")),
        "{}",
        error.message
    );
}
