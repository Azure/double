//! The HTTP tests of the `event-hubs` service. The service registry lists this file among the
//! service's paths, so its build adds its tests here without changing the shared list of test
//! modules in `main.rs`.
//!
//! Resource Manager creates an Event Hubs namespace, its event hubs and consumer groups, and lists
//! the keys of the namespace's `RootManageSharedAccessKey` rule, as the pinned specification of
//! `Microsoft.EventHub` at api-version 2026-01-01 describes them. The tests over AMQP drive the
//! listener frame by frame, as Azure.Messaging.EventHubs 5.12.2 does. The acceptance suite in
//! `tests/acceptance/event-hubs` drives it with that client.

use std::net::TcpStream;

use azure_double_amqp::serde_amqp::{self, Value as AmqpValue};
use azure_double_amqp::types::definitions::{
    AmqpError, Error, ErrorCondition, Handle, LinkError, ReceiverSettleMode, Role, SenderSettleMode,
};
use azure_double_amqp::types::messaging::annotations::OwnedKey;
use azure_double_amqp::types::messaging::{
    ApplicationProperties, DeliveryState, MessageId, Properties, Source, Target, TargetArchetype,
};
use azure_double_amqp::types::performatives::{
    Attach, Begin, ChannelMax, Detach, Flow, MaxFrameSize, Open, Performative, Transfer,
};
use azure_double_amqp::types::primitives::{Array, Binary, OrderedMap, SimpleValue, Symbol};
use azure_double_amqp::{Message, Outgoing};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use serde_json::{Value, json};

use crate::support::amqp_client;
use crate::support::authority::{form, random, send as post};
use crate::support::child::HANG_LIMIT;
use crate::support::instance::Instance;
use crate::support::tls_client::{StateHome, client, export_root};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const GROUP: &str = "hubs-group";
const VERSION: &str = "2026-01-01";
const NAMESPACE: &str = "fixturehubs";

/// Resource Manager on an instance, with a tenant that owns [`SUBSCRIPTION`] and the resource
/// group [`GROUP`], and a token for it from the instance's sign-in authority.
struct Arm<'a> {
    server: &'a Instance,
    token: String,
}

impl<'a> Arm<'a> {
    fn new(server: &'a Instance) -> Self {
        let secret = random();
        let tenant = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "applications": [{"id": CLIENT, "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": "77777777-7777-4777-8777-777777777777", "appId": CLIENT},
                {"id": "88888888-8888-4888-8888-888888888888", "appId": ARM_APP,
                    "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                        "https://management.azure.com"]}],
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First",
                "state": "Enabled"}]
        });
        let imported = server.call(
            "POST",
            "/api/management/tenants",
            None,
            Some(&json!({"document": tenant}).to_string()),
        );
        assert_eq!(imported.status, 200, "{}", imported.text());
        let issued = post(
            server.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &secret),
                ("scope", "https://management.azure.com/.default"),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        let token = issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned();
        let arm = Self { server, token };
        let created = arm.send(
            "PUT",
            &format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}?api-version=2024-11-01"),
            &json!({"location": "westus"}),
        );
        assert_eq!(created.0, 201, "{}", created.1);
        arm
    }

    /// Sends a request with the token, and returns its status, JSON body, and `Location` header.
    fn exchange(&self, method: &str, path: &str, body: &Value) -> (u16, Value, Option<String>) {
        let bearer = format!("Bearer {}", self.token);
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let answer = post(
            self.server.endpoint("resourceManager"),
            method,
            path,
            &body,
            &[("Authorization", &bearer), ("Accept", "application/json")],
        );
        let location = answer.header("location").map(str::to_owned);
        (
            answer.status,
            serde_json::from_str(&answer.body).unwrap_or_default(),
            location,
        )
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let (status, body, _) = self.exchange(method, path, body);
        (status, body)
    }
}

/// The path of [`NAMESPACE`], with `rest` after it, at api-version [`VERSION`].
fn path(rest: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.EventHub/namespaces/{NAMESPACE}{rest}?api-version={VERSION}"
    )
}

/// Creates [`NAMESPACE`], which the first answer gives as provisioned.
fn create_namespace(arm: &Arm<'_>) -> Value {
    create_namespace_of(arm, "Standard")
}

/// Creates [`NAMESPACE`] with the SKU `sku`.
fn create_namespace_of(arm: &Arm<'_>, sku: &str) -> Value {
    let (status, body) = arm.send(
        "PUT",
        &path(""),
        &json!({"location": "westus", "sku": {"name": sku}}),
    );
    assert_eq!(status, 200, "{body}");
    body
}

// covers: event-hubs Namespaces_CreateOrUpdate
// covers: event-hubs Namespaces_Get
// covers: event-hubs Namespaces_GetAuthorizationRule
// covers: event-hubs Namespaces_ListKeys
#[test]
fn a_namespace_has_a_root_rule_with_generated_keys() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    let created = create_namespace(&arm);
    assert_eq!(created["name"], NAMESPACE);
    assert_eq!(created["sku"]["name"], "Standard");
    assert_eq!(created["properties"]["provisioningState"], "Succeeded");
    let (status, read) = arm.send("GET", &path(""), &Value::Null);
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["id"], created["id"]);
    // `--event-hubs-port` serves the listener on a port of `localhost`, so the namespace's host
    // is its name as the first label under that name.
    let endpoint = read["properties"]["serviceBusEndpoint"].as_str().unwrap();
    let host = endpoint
        .strip_prefix("https://")
        .and_then(|rest| rest.strip_suffix(":443/"))
        .unwrap_or_default();
    assert!(host.starts_with(&format!("{NAMESPACE}.")), "{endpoint}");
    let rule_path = path("/authorizationRules/RootManageSharedAccessKey");
    let (status, rule) = arm.send("GET", &rule_path, &Value::Null);
    assert_eq!(status, 200, "{rule}");
    assert_eq!(rule["name"], "RootManageSharedAccessKey");
    assert!(
        rule["properties"]["rights"]
            .as_array()
            .unwrap()
            .contains(&json!("Manage"))
    );
    let keys_path = path("/authorizationRules/RootManageSharedAccessKey/listKeys");
    let (status, keys) = arm.send("POST", &keys_path, &Value::Null);
    assert_eq!(status, 200, "{keys}");
    for (key, connection) in [
        ("primaryKey", "primaryConnectionString"),
        ("secondaryKey", "secondaryConnectionString"),
    ] {
        let key = keys[key].as_str().unwrap();
        assert_ne!(key, "");
        assert_eq!(
            keys[connection],
            format!(
                "Endpoint=sb://{host}/;SharedAccessKeyName=RootManageSharedAccessKey;SharedAccessKey={key}"
            )
        );
    }
    assert_ne!(keys["primaryKey"], keys["secondaryKey"]);
    let (status, _) = arm.send(
        "POST",
        &path("/authorizationRules/Other/listKeys"),
        &Value::Null,
    );
    assert_eq!(status, 404);
}

// covers: event-hubs EventHubs_CreateOrUpdate
// covers: event-hubs EventHubs_Get
// covers: event-hubs EventHubs_ListByNamespace
// covers: event-hubs EventHubs_Delete
// covers: event-hubs ConsumerGroups_CreateOrUpdate
// covers: event-hubs ConsumerGroups_ListByEventHub
#[test]
fn event_hubs_and_consumer_groups_are_created_read_listed_and_deleted() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for (name, count) in [("telemetry", 4), ("audit.log", 2)] {
        let body = json!({"properties": {"partitionCount": count}});
        let (status, hub) = arm.send("PUT", &path(&format!("/eventhubs/{name}")), &body);
        assert_eq!(status, 200, "{hub}");
        assert_eq!(hub["name"], name);
        assert_eq!(hub["properties"]["partitionCount"], count);
    }
    let (status, hub) = arm.send("GET", &path("/eventhubs/telemetry"), &Value::Null);
    assert_eq!(status, 200, "{hub}");
    assert_eq!(hub["properties"]["partitionCount"], 4);
    assert_eq!(
        hub["properties"]["partitionIds"],
        json!(["0", "1", "2", "3"])
    );
    let names = |arm: &Arm<'_>, rest: &str| -> Vec<String> {
        let (status, list) = arm.send("GET", &path(rest), &Value::Null);
        assert_eq!(status, 200, "{list}");
        list["value"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&arm, "/eventhubs"), ["audit.log", "telemetry"]);
    let groups = "/eventhubs/telemetry/consumergroups";
    assert_eq!(names(&arm, groups), ["$Default"]);
    let (status, group) = arm.send("PUT", &path(&format!("{groups}/dashboard")), &json!({}));
    assert_eq!(status, 200, "{group}");
    assert_eq!(group["name"], "dashboard");
    assert_eq!(names(&arm, groups), ["$Default", "dashboard"]);
    let (status, _) = arm.send("DELETE", &path("/eventhubs/audit.log"), &Value::Null);
    assert_eq!(status, 200);
    let (status, _) = arm.send("DELETE", &path("/eventhubs/audit.log"), &Value::Null);
    assert_eq!(status, 204);
    assert_eq!(names(&arm, "/eventhubs"), ["telemetry"]);
    let (status, _) = arm.send("GET", &path("/eventhubs/audit.log"), &Value::Null);
    assert_eq!(status, 404);
}

/// Sends `properties` for the event hub `name`, and returns the status, the error code and the
/// properties of the answer.
fn put_hub(arm: &Arm<'_>, name: &str, properties: &Value) -> (u16, Value, Value) {
    let body = json!({"properties": properties});
    let (status, answer) = arm.send("PUT", &path(&format!("/eventhubs/{name}")), &body);
    (
        status,
        answer["error"]["code"].clone(),
        answer["properties"].clone(),
    )
}

#[test]
fn an_event_hub_has_four_partitions_unless_its_request_names_1_to_32() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, hub) = arm.send("PUT", &path("/eventhubs/default"), &json!({}));
    assert_eq!(status, 200, "{hub}");
    assert_eq!(hub["properties"]["partitionCount"], 4);
    for (count, code) in [
        (0, "InvalidResourceDefinitionBadRequest"),
        (33, "MessagingGatewayBadRequest"),
    ] {
        let (status, error, _) = put_hub(&arm, "orders", &json!({"partitionCount": count}));
        assert_eq!((status, error), (400, json!(code)), "{count}");
    }
    let (status, _, _) = put_hub(&arm, "orders", &json!({"partitionCount": 2}));
    assert_eq!(status, 200);
    // A request without a count asks for four.
    for properties in [json!({"partitionCount": 3}), json!({})] {
        let (status, error, _) = put_hub(&arm, "orders", &properties);
        let expected = (400, json!("MessagingGatewayBadRequest"));
        assert_eq!((status, error), expected, "{properties}");
    }
}

#[test]
fn an_event_hub_returns_the_retention_its_request_names() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let hours = |hours: u64| json!({"retentionDescription": {"cleanupPolicy": "Delete", "retentionTimeInHours": hours}});
    let mut both = hours(72);
    both["messageRetentionInDays"] = json!(2);
    for (properties, expected_hours, days) in [
        (json!({}), 168, 7),
        (json!({"messageRetentionInDays": 1}), 24, 1),
        (hours(1), 1, 1),
        (hours(25), 25, 2),
        (hours(168), 168, 7),
        // The hours win over the days.
        (both, 72, 3),
        (
            json!({"retentionDescription": {"cleanupPolicy": "Delete"}}),
            24,
            1,
        ),
        // An update without a retention goes back to seven days.
        (json!({}), 168, 7),
    ] {
        let (status, error, hub) = put_hub(&arm, "orders", &properties);
        assert_eq!(status, 200, "{properties} {error}");
        assert_eq!(
            hub["retentionDescription"],
            json!({"cleanupPolicy": "Delete", "retentionTimeInHours": expected_hours}),
            "{properties}"
        );
        assert_eq!(hub["messageRetentionInDays"], days, "{properties}");
    }
    let (_, hub) = arm.send("GET", &path("/eventhubs/orders"), &Value::Null);
    assert_eq!(hub["properties"]["messageRetentionInDays"], 7);
}

#[test]
fn an_event_hub_refuses_a_retention_outside_its_tier() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    let hours = |hours: u64| json!({"retentionDescription": {"cleanupPolicy": "Delete", "retentionTimeInHours": hours}});
    let days = |days: u64| json!({"messageRetentionInDays": days});
    let refused = json!("MessagingGatewayBadRequest");
    create_namespace(&arm);
    for properties in [hours(0), hours(169), days(0), days(8)] {
        let (status, error, _) = put_hub(&arm, "orders", &properties);
        assert_eq!((status, &error), (400, &refused), "{properties}");
    }
    let without_policy = json!({"retentionDescription": {"retentionTimeInHours": 48}});
    let (status, error, _) = put_hub(&arm, "orders", &without_policy);
    let expected = (400, json!("RequestJsonDeserializationFailure"));
    assert_eq!((status, error), expected);
    for properties in [
        json!({"messageRetentionInDays": "3"}),
        json!({"retentionDescription": "Delete"}),
        json!({"retentionDescription": {"cleanupPolicy": "Compact"}}),
        json!({"retentionDescription": {"cleanupPolicy": "Delete", "retentionTimeInHours": "24"}}),
        json!({"retentionDescription": {"cleanupPolicy": "Delete", "minCompactionLagInMins": 5}}),
        json!({"messageRetentionInDays": 3, "retentionDescription": {"cleanupPolicy": "Delete"}}),
    ] {
        let (status, error, _) = put_hub(&arm, "orders", &properties);
        assert_eq!(
            (status, error),
            (501, json!("NotImplemented")),
            "{properties}"
        );
    }

    create_namespace_of(&arm, "Basic");
    for properties in [json!({}), days(2), hours(25)] {
        let (status, error, _) = put_hub(&arm, "orders", &properties);
        assert_eq!((status, &error), (400, &refused), "{properties}");
    }
    for properties in [days(1), hours(24)] {
        let (status, error, _) = put_hub(&arm, "orders", &properties);
        assert_eq!(status, 200, "{properties} {error}");
    }
}

/// Creates the event hub `name` with `partitions` partitions.
/// Each field that Azure Double has no behavior for gets `501` with its name, and the values that a
/// client can send back as it read them, or that ask for nothing, don't.
#[test]
fn a_write_with_a_field_that_has_no_behavior_is_refused() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    let namespace = |field: &str, value: Value| {
        let mut body = json!({"location": "westus", "sku": {"name": "Standard"}, "properties": {}});
        match field.strip_prefix("properties.") {
            Some(property) => body["properties"][property] = value,
            None => body[field] = value,
        }
        arm.send("PUT", &path(""), &body)
    };
    for (field, value) in [
        ("properties.kafkaEnabled", json!(true)),
        ("properties.zoneRedundant", json!(true)),
        ("properties.alternateName", json!("other")),
        ("identity", json!({"type": "SystemAssigned"})),
        ("kind", json!("v2")),
    ] {
        let (status, answer) = namespace(field, value);
        assert_eq!(status, 501, "{field}: {answer}");
        let name = field.trim_start_matches("properties.");
        let message = answer["error"]["message"].as_str().unwrap();
        assert!(message.contains(name), "{message}");
    }
    for (field, value) in [
        ("properties.kafkaEnabled", json!(false)),
        ("properties.zoneRedundant", json!(false)),
        ("properties.status", json!("Active")),
        ("systemData", json!({})),
        ("identity", Value::Null),
    ] {
        let (status, answer) = namespace(field, value);
        assert_eq!(status, 200, "{field}: {answer}");
    }
    for resource in [
        "/eventhubs/orders",
        "/eventhubs/orders/consumergroups/audit",
    ] {
        let write = |field: &str, value: Value| {
            let mut body = json!({"properties": {}});
            if !resource.ends_with("audit") {
                body["properties"]["partitionCount"] = json!(1);
            }
            body[field] = value;
            arm.send("PUT", &path(resource), &body)
        };
        let (status, answer) = write("tags", json!({"team": "orders"}));
        assert_eq!(status, 501, "{answer}");
        let (status, answer) = write("location", json!("westus"));
        assert_eq!(status, 200, "{answer}");
    }
}

fn create_event_hub(arm: &Arm<'_>, name: &str, partitions: u32) {
    let body = json!({"properties": {"partitionCount": partitions}});
    let (status, hub) = arm.send("PUT", &path(&format!("/eventhubs/{name}")), &body);
    assert_eq!(status, 200, "{hub}");
}

#[test]
fn a_write_with_another_case_keeps_the_first_name_and_id() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let body = json!({"properties": {"partitionCount": 1}});
    for (first, again) in [
        ("/eventhubs/Telemetry", "/eventhubs/TELEMETRY"),
        (
            "/eventhubs/telemetry/consumergroups/Audit",
            "/eventhubs/telemetry/consumergroups/audit",
        ),
        (
            "/eventhubs/telemetry/consumergroups/$Default",
            "/eventhubs/telemetry/consumergroups/$DEFAULT",
        ),
    ] {
        let body = if first.contains("consumergroups") {
            json!({})
        } else {
            body.clone()
        };
        let (status, created) = arm.send("PUT", &path(first), &body);
        assert_eq!(status, 200, "{created}");
        let (status, written) = arm.send("PUT", &path(again), &body);
        assert_eq!(status, 200, "{written}");
        assert_eq!(written["name"], first.rsplit('/').next().unwrap());
        assert_eq!(
            (&written["id"], &written["name"]),
            (&created["id"], &created["name"])
        );
        assert_eq!(
            written["properties"]["createdAt"],
            created["properties"]["createdAt"]
        );
    }
}

#[test]
fn a_write_needs_an_object_with_tags_of_strings() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    create_event_hub(&arm, "telemetry", 1);
    for target in [
        "",
        "/eventhubs/telemetry",
        "/eventhubs/telemetry/consumergroups/audit",
    ] {
        for body in [json!([]), json!(5), json!("text")] {
            let (status, answer) = arm.send("PUT", &path(target), &body);
            assert_eq!(status, 400, "{target} {body} {answer}");
        }
    }
    for tags in [json!([]), json!("a"), json!({"a": 1}), json!({"a": null})] {
        let body = json!({"location": "westus", "sku": {"name": "Standard"}, "tags": tags});
        let (status, answer) = arm.send("PUT", &path(""), &body);
        assert_eq!(status, 400, "{tags} {answer}");
    }
    let body = json!({"location": "westus", "sku": {"name": "Standard"}, "tags": {"a": "b"}});
    let (status, answer) = arm.send("PUT", &path(""), &body);
    assert_eq!((status, &answer["tags"]), (200, &json!({"a": "b"})));
}

#[test]
fn a_namespace_has_ten_event_hubs_and_a_standard_event_hub_twenty_consumer_groups() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for number in 0..10 {
        create_event_hub(&arm, &format!("hub{number}"), 1);
    }
    let body = json!({"properties": {"partitionCount": 1}});
    let (status, answer) = arm.send("PUT", &path("/eventhubs/one-more"), &body);
    assert_eq!(
        (status, &answer["error"]["code"]),
        (409, &json!("MessagingGatewayForbidden"))
    );
    create_event_hub(&arm, "hub0", 1);
    let (status, _) = arm.send("DELETE", &path("/eventhubs/hub1"), &Value::Null);
    assert_eq!(status, 200);
    create_event_hub(&arm, "one-more", 1);

    let group = |name: &str| {
        let group = path(&format!("/eventhubs/hub0/consumergroups/{name}"));
        let (status, answer) = arm.send("PUT", &group, &json!({}));
        (status, answer["error"]["code"].clone())
    };
    // $Default doesn't count toward the 20.
    for number in 0..20 {
        assert_eq!(group(&format!("group{number}")).0, 200, "{number}");
    }
    assert_eq!(group("one-more"), (409, json!("MessagingGatewayForbidden")));
    assert_eq!(group("group0").0, 200);
    assert_eq!(group("$Default").0, 200);
}

#[test]
fn a_basic_event_hub_has_only_the_default_consumer_group() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace_of(&arm, "Basic");
    let day = json!({"partitionCount": 1, "messageRetentionInDays": 1});
    assert_eq!(put_hub(&arm, "telemetry", &day).0, 200);
    let group = |name: &str| {
        let group = path(&format!("/eventhubs/telemetry/consumergroups/{name}"));
        let (status, answer) = arm.send("PUT", &group, &json!({}));
        (status, answer["error"]["code"].clone())
    };
    assert_eq!(group("$Default").0, 200);
    assert_eq!(group("audit"), (400, json!("MessagingGatewayBadRequest")));
}

/// The wildcard origin the request tests over AMQP serve, with a port the system picks.
const WILDCARD: &str = "amqps://*.event-hubs.azure-double.localhost:0";
/// The host name of [`NAMESPACE`] under [`WILDCARD`].
const HOST: &str = "fixturehubs.event-hubs.azure-double.localhost";
/// The SASL mechanism that Azure.Messaging.EventHubs 5.12.2 signs in with.
const MSSBCBS: &str = "MSSBCBS";
/// The address the client's receiver on `$management` names, which each request's reply-to
/// names too.
const REPLY_TO: &str = "management-replies";

/// Percent-encodes `text` as a shared access signature's `sr` and `sig` fields are encoded, with
/// only unreserved characters left as they are.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// A shared access signature for `resource`, signed with `key` of the namespace's
/// `RootManageSharedAccessKey` rule, which expires at the start of 2100: the form that
/// Microsoft documents in [Authenticate access to Event Hubs resources using shared access
/// signatures](https://learn.microsoft.com/azure/event-hubs/authenticate-shared-access-signature).
fn signature(resource: &str, key: &str) -> String {
    let expiry = 4_102_444_800_u64;
    let resource = encode(resource);
    let key = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
    let signed = hmac::sign(&key, format!("{resource}\n{expiry}").as_bytes());
    let sig = encode(&STANDARD.encode(signed.as_ref()));
    format!(
        "SharedAccessSignature sr={resource}&sig={sig}&se={expiry}&skn=RootManageSharedAccessKey"
    )
}

/// An AMQP 1.0 connection over TLS to the Event Hubs listener, driven frame by frame.
struct Amqp {
    stream: StreamOwned<ClientConnection, TcpStream>,
}

impl Amqp {
    /// Connects to `port` on the loopback address, trusting the installation root, and names
    /// [`HOST`] in the TLS handshake and the open. Signs in with `mechanism`, and begins a session
    /// on channel 0.
    fn connect(state: &StateHome, port: u16, mechanism: &str) -> Self {
        let name = ServerName::try_from(HOST).expect("a server name");
        let connection =
            ClientConnection::new(client(&export_root(BIN, state)), name).expect("a TLS client");
        let socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
        socket
            .set_read_timeout(Some(HANG_LIMIT))
            .expect("the timeout is valid");
        let mut amqp = Self {
            stream: StreamOwned::new(connection, socket),
        };
        amqp_client::sign_in(&mut amqp.stream, HOST, mechanism);
        let open = Open {
            container_id: "event-hubs-request-test".to_owned(),
            hostname: Some(HOST.to_owned()),
            max_frame_size: MaxFrameSize(65536),
            channel_max: ChannelMax::default(),
            idle_time_out: None,
            outgoing_locales: None,
            incoming_locales: None,
            offered_capabilities: None,
            desired_capabilities: None,
            properties: None,
        };
        amqp.send(&Performative::Open(open), &[]);
        assert!(matches!(amqp.receive().0, Performative::Open(_)));
        let begin = Begin {
            remote_channel: None,
            next_outgoing_id: 1,
            incoming_window: u32::MAX,
            outgoing_window: u32::MAX,
            handle_max: Handle::default(),
            offered_capabilities: None,
            desired_capabilities: None,
            properties: None,
        };
        amqp.send(&Performative::Begin(begin), &[]);
        assert!(matches!(amqp.receive().0, Performative::Begin(_)));
        amqp
    }

    fn send(&mut self, performative: &Performative, payload: &[u8]) {
        let mut body = serde_amqp::to_vec(performative).expect("the value encodes");
        body.extend_from_slice(payload);
        amqp_client::send_frame(&mut self.stream, 0, &body);
    }

    /// Reads the next performative that isn't an empty frame or a flow, with its payload.
    fn receive(&mut self) -> (Performative, Vec<u8>) {
        loop {
            let (kind, _, body) = amqp_client::frame(&mut self.stream);
            assert_eq!(kind, 0);
            if body.is_empty() {
                continue;
            }
            let performative: Performative =
                serde_amqp::from_slice(&body).expect("the listener's frame decodes");
            if matches!(performative, Performative::Flow(_)) {
                continue;
            }
            // The descriptor, the format code of the list of fields, its size, and the list.
            let length = match body[3] {
                0xc0 => 5 + usize::from(body[4]),
                0xd0 => 8 + u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as usize,
                code => panic!("{code:#x} isn't a list with fields"),
            };
            return (performative, body[length..].to_vec());
        }
    }

    /// Attaches the link `handle` in `role`, whose source is `source` and target is `target`.
    fn attach(&mut self, handle: u32, role: Role, source: &str, target: &str) {
        let attached = self.open_link(link(handle, role, source, target));
        assert_eq!(attached, Ok(()));
    }

    /// Attaches `attach`, or returns the error that the listener refuses it with.
    fn open_link(&mut self, attach: Attach) -> Result<(), Error> {
        let role = attach.role.clone();
        self.send(&Performative::Attach(attach), &[]);
        let (Performative::Attach(reply), _) = self.receive() else {
            panic!("the reply to an attach is an attach");
        };
        // The reply to an attach that is refused has no terminus at the listener's end.
        let accepted = match role {
            Role::Sender => reply.target.is_some(),
            Role::Receiver => reply.source.is_some(),
        };
        if accepted {
            Ok(())
        } else {
            Err(self.detached())
        }
    }

    /// Reads a detach, and returns its error.
    fn detached(&mut self) -> Error {
        let (Performative::Detach(detach), _) = self.receive() else {
            panic!("the listener detaches the link");
        };
        detach.error.expect("the detach has an error")
    }

    /// Puts the shared access signature `token` on `$cbs`, over links with the handles 10 and 11,
    /// and returns the status code of the answer.
    fn put_token(&mut self, token: &str) -> i32 {
        self.attach(10, Role::Sender, "cbs-replies", "$cbs");
        self.attach(11, Role::Receiver, "$cbs", "cbs-replies");
        self.credit(11, 1);
        let mut application = OrderedMap::new();
        for (name, value) in [
            ("operation", "put-token"),
            ("type", "servicebus.windows.net:sastoken"),
            ("name", "amqps://fixture/telemetry"),
        ] {
            application.insert(name.to_owned(), SimpleValue::String(value.to_owned()));
        }
        let properties = Properties {
            message_id: Some(MessageId::Ulong(1)),
            reply_to: Some("cbs-replies".to_owned()),
            ..Properties::default()
        };
        let request = Outgoing::bare(
            &properties,
            &ApplicationProperties(application),
            &AmqpValue::String(token.to_owned()),
        );
        let request = request.expect("the request encodes");
        self.send(&Performative::Transfer(transfer(10, 0, 0, true)), &request);
        let (Performative::Transfer(_), payload) = self.receive() else {
            panic!("the $cbs node answers the request");
        };
        let reply = Message::decode(&payload).expect("the reply decodes");
        let application = reply.application_properties.expect("the reply's status");
        let Some(SimpleValue::Int(status)) = application.0.get("status-code") else {
            panic!("the reply has an int status-code: {application:?}")
        };
        *status
    }

    /// Sends `payload` unsettled in the message format `format` on the link `handle`, and returns
    /// the error that the listener rejects it with, if it does.
    fn publish(
        &mut self,
        handle: u32,
        delivery: u32,
        format: u32,
        payload: &[u8],
    ) -> Option<Error> {
        let transfer = transfer(handle, delivery, format, false);
        self.send(&Performative::Transfer(transfer), payload);
        let (Performative::Disposition(disposition), _) = self.receive() else {
            panic!("an unsettled message gets a disposition");
        };
        assert_eq!((disposition.first, disposition.settled), (delivery, true));
        match disposition.state {
            Some(DeliveryState::Accepted(_)) => None,
            Some(DeliveryState::Rejected(rejected)) => Some(rejected.error.expect("an error")),
            other => panic!("{other:?}"),
        }
    }

    /// Reads the event with the body `body`.
    fn event(&mut self, body: &[u8]) {
        let (Performative::Transfer(_), payload) = self.receive() else {
            panic!("the receiver gets the event");
        };
        let event = Message::decode(&payload).expect("the event decodes");
        assert_eq!(event.data(), [body.to_vec()]);
    }

    /// Gives the receiver link `handle` credit for `credit` messages.
    fn credit(&mut self, handle: u32, credit: u32) {
        let flow = Flow {
            next_incoming_id: Some(0),
            incoming_window: u32::MAX,
            next_outgoing_id: 1,
            outgoing_window: u32::MAX,
            handle: Some(Handle(handle)),
            delivery_count: Some(0),
            link_credit: Some(credit),
            available: None,
            drain: false,
            echo: false,
            properties: None,
        };
        self.send(&Performative::Flow(flow), &[]);
    }
}

/// An attach of the link `handle` in `role`, whose source is `source` and target is `target`.
fn link(handle: u32, role: Role, source: &str, target: &str) -> Attach {
    Attach {
        name: format!("link-{handle}"),
        handle: Handle(handle),
        initial_delivery_count: (role == Role::Sender).then_some(0),
        role,
        snd_settle_mode: SenderSettleMode::Mixed,
        rcv_settle_mode: ReceiverSettleMode::First,
        source: Some(Box::new(Source {
            address: Some(source.to_owned()),
            ..Source::default()
        })),
        target: Some(Box::new(TargetArchetype::Target(Target {
            address: Some(target.to_owned()),
            ..Target::default()
        }))),
        unsettled: None,
        incomplete_unsettled: false,
        max_message_size: None,
        offered_capabilities: None,
        desired_capabilities: None,
        properties: None,
    }
}

/// The receiver that `AmqpConnectionScope` attaches to partition 0 of `telemetry` through
/// `$Default`: from the start of the partition, with the owner level `level` when it's given.
fn receiver(handle: u32, level: Option<i64>) -> Attach {
    const SELECTOR: &str = "apache.org:selector-filter:string";
    let source = "telemetry/ConsumerGroups/$Default/Partitions/0";
    let mut attach = link(handle, Role::Receiver, source, "reader");
    let mut filter = OrderedMap::new();
    filter.insert(
        Symbol::from(SELECTOR),
        AmqpValue::String("amqp.annotation.x-opt-offset > -1".to_owned()),
    );
    attach.source = Some(Box::new(Source {
        address: Some(source.to_owned()),
        filter: Some(filter),
        ..Source::default()
    }));
    attach.properties = level.map(|level| {
        let mut properties = OrderedMap::new();
        properties.insert(Symbol::from("com.microsoft:epoch"), AmqpValue::Long(level));
        properties
    });
    attach
}

/// A transfer of a whole message in the message format `format` on the link `handle`.
fn transfer(handle: u32, delivery: u32, format: u32, settled: bool) -> Transfer {
    Transfer {
        handle: Handle(handle),
        delivery_id: Some(delivery),
        delivery_tag: Some(Binary::from(delivery.to_be_bytes().to_vec())),
        message_format: Some(format),
        settled: Some(settled),
        more: false,
        rcv_settle_mode: None,
        state: None,
        resume: false,
        aborted: false,
        batchable: false,
    }
}

/// A string as AMQP encodes one shorter than 256 bytes: str8-utf8, code 0xa1.
fn str8(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xa1, u8::try_from(text.len()).expect("a short string")];
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

/// A described section whose descriptor is the small ulong `code` and whose value is a list32
/// (0xd0) or map32 (0xd1) `kind` of `count` elements.
fn section(code: u8, kind: u8, count: u32, elements: &[u8]) -> Vec<u8> {
    let size = u32::try_from(elements.len() + 4).expect("a section that fits");
    let mut bytes = vec![0x00, 0x53, code, kind];
    bytes.extend_from_slice(&size.to_be_bytes());
    bytes.extend_from_slice(&count.to_be_bytes());
    bytes.extend_from_slice(elements);
    bytes
}

/// A READ request to `$management` as Azure.Messaging.EventHubs 5.12.2 builds one in
/// `AmqpManagement.cs`: properties with the message ID `id` and the reply-to [`REPLY_TO`], the
/// request in its application properties, and no body section. Encoded byte by byte, so the
/// request doesn't depend on the encoder that the listener's crate uses.
fn read_request(id: u8, application: &[(&str, &str)]) -> Vec<u8> {
    // message-id as a smallulong, then user-id, to, and subject null, then reply-to.
    let mut properties = vec![0x53, id, 0x40, 0x40, 0x40];
    properties.extend(str8(REPLY_TO));
    let mut map = Vec::new();
    for (key, value) in application {
        map.extend(str8(key));
        map.extend(str8(value));
    }
    let count = u32::try_from(application.len() * 2).expect("a short map");
    let mut payload = section(0x73, 0xd0, 5, &properties);
    payload.extend(section(0x74, 0xd1, count, &map));
    payload
}

/// A reply from `$management`: its status code and description, and its body.
type Reply = (i32, String, AmqpValue);

/// Sends `request` settled on the link with handle 0, and reads the reply on the link with
/// handle 1, which correlates it by message ID `id`.
fn exchange(amqp: &mut Amqp, delivery: u32, id: u8, request: &[u8]) -> Reply {
    let transfer = transfer(0, delivery, 0, true);
    amqp.send(&Performative::Transfer(transfer), request);
    let (Performative::Transfer(reply), payload) = amqp.receive() else {
        panic!("a settled request gets no disposition, only its reply")
    };
    assert_eq!(reply.handle, Handle(1));
    let reply = Message::decode(&payload).expect("the reply decodes");
    let properties = reply.properties.expect("the reply has properties");
    assert_eq!(
        properties.correlation_id,
        Some(MessageId::Ulong(u64::from(id)))
    );
    assert_eq!(properties.to.as_deref(), Some(REPLY_TO));
    let application = reply
        .application_properties
        .expect("the reply has application properties");
    let Some(SimpleValue::Int(status)) = application.0.get("status-code") else {
        panic!("the reply has an int status-code: {application:?}")
    };
    let Some(SimpleValue::String(description)) = application.0.get("status-description") else {
        panic!("the reply has a status-description: {application:?}")
    };
    // The reply doesn't also send the status under the name that Service Bus uses.
    assert_eq!(application.0.get("statusCode"), None);
    // The body is an amqp-value section, whose descriptor is the small ulong 0x77.
    let start = payload
        .windows(3)
        .position(|bytes| bytes == [0x00, 0x53, 0x77])
        .expect("the reply has an amqp-value section");
    let body = serde_amqp::from_slice(&payload[start + 3..]).expect("the body decodes");
    (*status, description.clone(), body)
}

/// The field `name` of the map that a reply carries.
fn field<'a>(reply: &'a Reply, name: &str) -> &'a AmqpValue {
    let AmqpValue::Map(map) = &reply.2 else {
        panic!("the body is a map: {:?}", reply.2)
    };
    map.get(&AmqpValue::String(name.to_owned()))
        .unwrap_or_else(|| panic!("the body has {name}: {map:?}"))
}

/// An instance that serves [`WILDCARD`], with [`NAMESPACE`] and its event hub `telemetry` of 4
/// partitions, the port of its listener, and the namespace's primary key.
struct Hub {
    state: StateHome,
    server: Instance,
    port: u16,
    key: String,
    /// The Resource Manager token of [`Arm`].
    token: String,
}

impl Hub {
    fn start(name: &str) -> Self {
        let state = StateHome::new(name);
        let server =
            Instance::start_with(BIN, &["--event-hubs-origin", WILDCARD], &[state.variable()]);
        let arm = Arm::new(&server);
        create_namespace(&arm);
        create_event_hub(&arm, "telemetry", 4);
        let keys_path = path("/authorizationRules/RootManageSharedAccessKey/listKeys");
        let (status, keys) = arm.send("POST", &keys_path, &Value::Null);
        assert_eq!(status, 200, "{keys}");
        let key = keys["primaryKey"]
            .as_str()
            .expect("a primary key")
            .to_owned();
        let port = server
            .endpoint("eventHubs")
            .strip_prefix("amqps://*.event-hubs.azure-double.localhost:")
            .and_then(|port| port.trim_end_matches('/').parse::<u16>().ok())
            .expect("the wildcard origin with its port");
        let token = arm.token;
        Self {
            state,
            server,
            port,
            key,
            token,
        }
    }

    fn arm(&self) -> Arm<'_> {
        Arm {
            server: &self.server,
            token: self.token.clone(),
        }
    }

    /// A connection with a signature for `telemetry`.
    fn connect(&self) -> Amqp {
        let mut amqp = Amqp::connect(&self.state, self.port, MSSBCBS);
        let token = signature(&format!("sb://{HOST}/telemetry"), &self.key);
        assert_eq!(amqp.put_token(&token), 200);
        amqp
    }
}

fn string(text: &str) -> AmqpValue {
    AmqpValue::String(text.to_owned())
}

/// azure-eventhub 5.15.1 for Python signs in with ANONYMOUS, and then puts its token as the .NET
/// client does.
#[test]
fn a_client_that_signs_in_with_anonymous_puts_its_token_over_amqp() {
    let hub = Hub::start("event-hubs-anonymous");
    let mut amqp = Amqp::connect(&hub.state, hub.port, "ANONYMOUS");
    let token = signature(&format!("sb://{HOST}/telemetry"), &hub.key);
    assert_eq!(amqp.put_token(&token), 200);
    amqp.attach(0, Role::Sender, "writer", "telemetry");
}

/// The released client's READ request to `$management` has no body section and is sent settled,
/// and the listener answers it from the request's application properties and the event hub that
/// Resource Manager created.
#[test]
fn a_management_read_without_a_body_is_answered_over_amqp() {
    let hub = Hub::start("event-hubs-management");
    let mut amqp = Amqp::connect(&hub.state, hub.port, MSSBCBS);
    amqp.attach(0, Role::Sender, REPLY_TO, "$management");
    amqp.attach(1, Role::Receiver, "$management", REPLY_TO);
    amqp.credit(1, 10);

    let token = signature(&format!("sb://{HOST}/telemetry"), &hub.key);
    let read = |kind: &str, partition: Option<&str>| -> Vec<(String, String)> {
        let mut fields = vec![
            ("name", "telemetry"),
            ("operation", "READ"),
            ("type", kind),
            ("security_token", token.as_str()),
        ];
        fields.extend(partition.map(|id| ("partition", id)));
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    };
    let request = |id: u8, fields: &[(String, String)]| {
        let pairs: Vec<(&str, &str)> = fields
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        read_request(id, &pairs)
    };

    let properties = request(1, &read("com.microsoft:eventhub", None));
    let reply = exchange(&mut amqp, 0, 1, &properties);
    assert_eq!((reply.0, reply.1.as_str()), (200, "OK"));
    assert_eq!(field(&reply, "name"), &string("telemetry"));
    assert!(matches!(
        field(&reply, "created_at"),
        AmqpValue::Timestamp(_)
    ));
    let ids = ["0", "1", "2", "3"].map(string).to_vec();
    assert_eq!(
        field(&reply, "partition_ids"),
        &AmqpValue::Array(Array::from(ids))
    );
    let partition = request(2, &read("com.microsoft:partition", Some("3")));
    let reply = exchange(&mut amqp, 1, 2, &partition);
    assert_eq!(reply.0, 200);
    for (name, value) in [
        ("name", string("telemetry")),
        ("partition", string("3")),
        ("begin_sequence_number", AmqpValue::Long(-1)),
        ("last_enqueued_sequence_number", AmqpValue::Long(-1)),
        ("last_enqueued_offset", string("-1")),
        ("is_partition_empty", AmqpValue::Bool(true)),
    ] {
        assert_eq!(field(&reply, name), &value, "{name}");
    }
    assert!(matches!(
        field(&reply, "last_enqueued_time_utc"),
        AmqpValue::Timestamp(_)
    ));
    // The event hub has partitions 0 to 3, so the request's partition decides the answer.
    let missing = request(3, &read("com.microsoft:partition", Some("4")));
    assert_eq!(exchange(&mut amqp, 2, 3, &missing).0, 404);

    // A request without a security token is refused.
    let unsigned = read_request(
        4,
        &[
            ("name", "telemetry"),
            ("operation", "READ"),
            ("type", "com.microsoft:eventhub"),
        ],
    );
    assert_eq!(exchange(&mut amqp, 3, 4, &unsigned).0, 401);
}

/// A data section: the descriptor 0x75, and a vbin8, or a vbin32 for 256 bytes or more.
fn data(bytes: &[u8]) -> Vec<u8> {
    let mut section = vec![0x00, 0x53, 0x75];
    if let Ok(length) = u8::try_from(bytes.len()) {
        section.extend_from_slice(&[0xa0, length]);
    } else {
        let length = u32::try_from(bytes.len()).expect("the body fits a 32-bit size");
        section.push(0xb0);
        section.extend_from_slice(&length.to_be_bytes());
    }
    section.extend_from_slice(bytes);
    section
}

/// The message format that `AmqpMessageConverter` gives a batch.
const BATCH: u32 = 0x8001_3700;

/// The batch's events arrive as separate events, in order, with the annotations that
/// `AmqpAnnotatedMessageExtensions` reads.
#[test]
fn a_batch_sent_to_a_partition_is_received_as_its_events_over_amqp() {
    let hub = Hub::start("event-hubs-batch");
    let mut amqp = hub.connect();
    amqp.attach(0, Role::Sender, "writer", "telemetry/Partitions/0");
    let batch = [data(&data(b"one")), data(&data(b"two"))].concat();
    assert_eq!(amqp.publish(0, 1, BATCH, &batch), None);
    // A batch whose body is an amqp-value has no event to store.
    let refused = amqp.publish(0, 2, BATCH, &[0x00, 0x53, 0x77, 0xa1, 1, b'a']);
    let refused = refused.expect("the batch is rejected");
    assert_eq!(
        refused.condition,
        ErrorCondition::from(AmqpError::DecodeError)
    );

    assert_eq!(amqp.open_link(receiver(1, None)), Ok(()));
    amqp.credit(1, 10);
    for (index, body) in [b"one", b"two"].into_iter().enumerate() {
        let (Performative::Transfer(_), payload) = amqp.receive() else {
            panic!("the receiver gets the event");
        };
        let event = Message::decode(&payload).expect("the event decodes");
        assert_eq!(event.data(), [body.to_vec()]);
        let annotations = event.annotations.expect("the event has annotations").0;
        let annotation = |name: &str| annotations.get(&OwnedKey::Symbol(Symbol::from(name)));
        let index = i64::try_from(index).unwrap();
        assert_eq!(
            annotation("x-opt-sequence-number"),
            Some(&AmqpValue::Long(index))
        );
        // The offset of an event is the count of bytes before it: 8 for the first event's section.
        assert_eq!(
            annotation("x-opt-offset"),
            Some(&string(&(index * 8).to_string()))
        );
        assert!(matches!(
            annotation("x-opt-enqueued-time"),
            Some(AmqpValue::Timestamp(_))
        ));
    }
}

/// Azure ignores the `max-message-size` in a receiver's attach.
#[test]
fn a_receiver_gets_an_event_larger_than_its_max_message_size_over_amqp() {
    let hub = Hub::start("event-hubs-receiver-limit");
    let mut amqp = hub.connect();
    amqp.attach(0, Role::Sender, "writer", "telemetry/Partitions/0");
    let events = [vec![b'a'; 10], vec![b'b'; 5000], vec![b'c'; 20]];
    let batch = events.each_ref().map(|body| data(&data(body))).concat();
    assert_eq!(amqp.publish(0, 1, BATCH, &batch), None);

    let mut limited = receiver(1, None);
    limited.max_message_size = Some(1000);
    assert_eq!(amqp.open_link(limited), Ok(()));
    amqp.credit(1, 10);
    for body in &events {
        amqp.event(body);
    }
}

/// `AmqpConnectionScope` sends the owner level as the link property `com.microsoft:epoch`, and
/// `AmqpError` reads `amqp:link:stolen` as `ConsumerDisconnected`.
#[test]
fn a_higher_owner_level_disconnects_a_receiver_over_amqp() {
    let hub = Hub::start("event-hubs-owner");
    let (mut first, mut second) = (hub.connect(), hub.connect());
    let stolen = ErrorCondition::from(LinkError::Stolen);
    assert_eq!(first.open_link(receiver(1, Some(1))), Ok(()));
    for level in [None, Some(0)] {
        let refused = second.open_link(receiver(1, level)).unwrap_err();
        assert_eq!(refused.condition, stolen, "{level:?}");
        let handle = Handle(1);
        let detach = Detach {
            handle,
            closed: true,
            error: None,
        };
        second.send(&Performative::Detach(detach), &[]);
    }
    assert_eq!(second.open_link(receiver(1, Some(2))), Ok(()));
    assert_eq!(first.detached().condition, stolen);
}

/// `AmqpConnectionScope` asks for the capability `com.microsoft:idempotent-producer`, and
/// `AmqpError` reads `amqp:not-implemented` as `NotSupportedException`.
#[test]
fn idempotent_publishing_is_refused_over_amqp() {
    let hub = Hub::start("event-hubs-idempotent");
    let mut amqp = hub.connect();
    let mut attach = link(0, Role::Sender, "writer", "telemetry/Partitions/0");
    attach.desired_capabilities = Some(Array::from(vec![Symbol::from(
        "com.microsoft:idempotent-producer",
    )]));
    let refused = amqp.open_link(attach).unwrap_err();
    assert_eq!(
        refused.condition,
        ErrorCondition::from(AmqpError::NotImplemented)
    );
}

/// The path of the resource group `group`, at the api-version of Resource Manager's groups.
fn group_path(group: &str) -> String {
    format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{group}?api-version=2024-11-01")
}

/// The path of the namespace `name` in the resource group `group`, at api-version [`VERSION`].
fn namespace_in(group: &str, name: &str) -> String {
    path("").replace(GROUP, group).replace(NAMESPACE, name)
}

/// Creates the namespace `name` in the resource group `group`.
fn create_in(arm: &Arm<'_>, group: &str, name: &str) {
    let body = json!({"location": "westus", "sku": {"name": "Basic"}});
    let (status, answer) = arm.send("PUT", &namespace_in(group, name), &body);
    assert_eq!(status, 200, "{answer}");
}

/// Deletes the resource group `group`, which Resource Manager does only when it holds nothing, and
/// waits until it's gone.
fn delete_group(arm: &Arm<'_>, group: &str) {
    let (status, answer) = arm.send("DELETE", &group_path(group), &Value::Null);
    assert_eq!(status, 202, "{answer}");
    for _ in 0..HANG_LIMIT.as_millis() / 100 {
        if arm.send("GET", &group_path(group), &Value::Null).0 == 404 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("{group} wasn't deleted");
}

/// The names that a list of namespaces returns across its pages, and the count in each page.
fn namespace_pages(arm: &Arm<'_>, scope: &str) -> (Vec<String>, Vec<usize>) {
    let mut next = format!("{scope}/providers/Microsoft.EventHub/namespaces?api-version={VERSION}");
    let (mut names, mut pages) = (Vec::new(), Vec::new());
    loop {
        let (status, page) = arm.send("GET", &next, &Value::Null);
        assert_eq!(status, 200, "{page}");
        let value = page["value"].as_array().expect("a list");
        pages.push(value.len());
        names.extend(
            value
                .iter()
                .map(|item| item["name"].as_str().expect("a name").to_owned()),
        );
        let Some(link) = page["nextLink"].as_str() else {
            return (names, pages);
        };
        let start = link.find("/subscriptions/").expect("a link to the list");
        link[start..].clone_into(&mut next);
    }
}

// covers: event-hubs Namespaces_Delete
#[test]
fn a_namespace_delete_removes_its_event_hubs_and_lets_its_group_be_deleted() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    create_event_hub(&arm, "telemetry", 1);
    let (status, _) = arm.send("DELETE", &group_path(GROUP), &Value::Null);
    assert_eq!(status, 501, "a group that holds a namespace isn't deleted");
    // The path of another resource group names no namespace, and deletes none.
    let (status, _) = arm.send(
        "PUT",
        &group_path("other-group"),
        &json!({"location": "westus"}),
    );
    assert_eq!(status, 201);
    let elsewhere = namespace_in("other-group", NAMESPACE);
    assert_eq!(arm.send("DELETE", &elsewhere, &Value::Null).0, 204);
    assert_eq!(arm.send("GET", &path(""), &Value::Null).0, 200);
    let (status, answer) = arm.send("DELETE", &path(""), &Value::Null);
    assert_eq!(status, 200, "{answer}");
    for rest in ["", "/eventhubs/telemetry"] {
        assert_eq!(arm.send("GET", &path(rest), &Value::Null).0, 404, "{rest}");
    }
    assert_eq!(arm.send("DELETE", &path(""), &Value::Null).0, 204);
    create_namespace(&arm);
    let (status, hubs) = arm.send("GET", &path("/eventhubs"), &Value::Null);
    assert_eq!((status, &hubs["value"]), (200, &json!([])));
    assert_eq!(arm.send("DELETE", &path(""), &Value::Null).0, 200);
    delete_group(&arm, GROUP);
}

// covers: event-hubs Namespaces_List
// covers: event-hubs Namespaces_ListByResourceGroup
#[test]
fn namespace_lists_page_across_resource_groups_and_leave_out_deleted_ones() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    let subscription = format!("/subscriptions/{SUBSCRIPTION}");
    let first = format!("{subscription}/resourceGroups/{GROUP}");
    let second = format!("{subscription}/resourceGroups/other-group");
    assert_eq!(namespace_pages(&arm, &subscription), (Vec::new(), vec![0]));
    let (status, answer) = arm.send(
        "PUT",
        &group_path("other-group"),
        &json!({"location": "westus"}),
    );
    assert_eq!(status, 201, "{answer}");
    let mut expected: Vec<String> = (0..101).map(|n| format!("listed-{n:03}")).collect();
    for name in expected.iter().rev() {
        create_in(&arm, GROUP, name);
    }
    create_in(&arm, "other-group", "other-namespace");
    assert_eq!(
        namespace_pages(&arm, &first),
        (expected.clone(), vec![100, 1])
    );
    assert_eq!(
        namespace_pages(&arm, &second),
        (vec!["other-namespace".to_owned()], vec![1])
    );
    expected.push("other-namespace".to_owned());
    assert_eq!(
        namespace_pages(&arm, &subscription),
        (expected.clone(), vec![100, 2])
    );
    let other = namespace_in("other-group", "other-namespace");
    assert_eq!(arm.send("DELETE", &other, &Value::Null).0, 200);
    delete_group(&arm, "other-group");
    expected.pop();
    assert_eq!(
        namespace_pages(&arm, &subscription),
        (expected, vec![100, 1])
    );
    let list = format!("{second}/providers/Microsoft.EventHub/namespaces?api-version={VERSION}");
    assert_eq!(arm.send("GET", &list, &Value::Null).0, 404);
}

// covers: event-hubs ConsumerGroups_Get
// covers: event-hubs ConsumerGroups_Delete
#[test]
fn a_consumer_group_is_read_and_deleted_and_the_default_one_stays() {
    let server = Instance::start(BIN, &["--event-hubs-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    create_event_hub(&arm, "telemetry", 1);
    let group = |name: &str| path(&format!("/eventhubs/telemetry/consumergroups/{name}"));
    let (status, default) = arm.send("GET", &group("$default"), &Value::Null);
    assert_eq!((status, &default["name"]), (200, &json!("$Default")));
    assert_eq!(arm.send("GET", &group("dashboard"), &Value::Null).0, 404);
    assert_eq!(arm.send("PUT", &group("Dashboard"), &json!({})).0, 200);
    let (status, read) = arm.send("GET", &group("dashboard"), &Value::Null);
    assert_eq!((status, &read["name"]), (200, &json!("Dashboard")));
    assert_eq!(arm.send("DELETE", &group("DASHBOARD"), &Value::Null).0, 200);
    assert_eq!(arm.send("DELETE", &group("dashboard"), &Value::Null).0, 204);
    assert_eq!(arm.send("GET", &group("dashboard"), &Value::Null).0, 404);
    // The Azure SDKs percent-encode the `$`.
    let (status, encoded) = arm.send("GET", &group("%24Default"), &Value::Null);
    assert_eq!((status, &encoded["name"]), (200, &json!("$Default")));
    let (status, encoded) = arm.send("PUT", &group("%24Default"), &json!({}));
    assert_eq!((status, &encoded["name"]), (200, &json!("$Default")));
    for name in ["$Default", "$DEFAULT", "%24Default"] {
        let (status, answer) = arm.send("DELETE", &group(name), &Value::Null);
        assert_eq!(status, 501, "{answer}");
    }
    assert_eq!(arm.send("GET", &group("$Default"), &Value::Null).0, 200);
}

/// A receiver of a deleted consumer group ends, and one of another group goes on.
#[test]
fn a_receiver_ends_with_its_deleted_consumer_group_over_amqp() {
    let hub = Hub::start("event-hubs-group-delete");
    let group = path("/eventhubs/telemetry/consumergroups/dashboard");
    assert_eq!(hub.arm().send("PUT", &group, &json!({})).0, 200);
    let mut amqp = hub.connect();
    assert_eq!(amqp.open_link(receiver(1, None)), Ok(()));
    let mut dashboard = receiver(2, None);
    let source = "telemetry/ConsumerGroups/dashboard/Partitions/0";
    dashboard.source.as_mut().expect("a source").address = Some(source.to_owned());
    assert_eq!(amqp.open_link(dashboard), Ok(()));
    assert_eq!(hub.arm().send("DELETE", &group, &Value::Null).0, 200);
    let (Performative::Detach(detach), _) = amqp.receive() else {
        panic!("the listener detaches the link");
    };
    assert_eq!(detach.handle, Handle(2));
    assert_eq!(
        detach.error.expect("an error").condition,
        ErrorCondition::from(AmqpError::NotFound)
    );
    amqp.attach(0, Role::Sender, "writer", "telemetry/Partitions/0");
    assert_eq!(amqp.publish(0, 0, 0, &data(b"after")), None);
    amqp.credit(1, 1);
    amqp.event(b"after");
}

/// Deleting a namespace ends the links to it, and neither it nor a later namespace of its name
/// takes the signatures made with its keys.
#[test]
fn a_deleted_namespace_ends_its_links_and_refuses_its_signatures_over_amqp() {
    let hub = Hub::start("event-hubs-namespace-delete");
    let mut amqp = hub.connect();
    amqp.attach(0, Role::Sender, "writer", "telemetry");
    assert_eq!(hub.arm().send("DELETE", &path(""), &Value::Null).0, 200);
    let not_found = ErrorCondition::from(AmqpError::NotFound);
    assert_eq!(amqp.detached().condition, not_found);
    let refused = amqp.open_link(link(1, Role::Sender, "writer", "telemetry"));
    assert_eq!(refused.unwrap_err().condition, not_found);
    let token = signature(&format!("sb://{HOST}/telemetry"), &hub.key);
    let mut other = Amqp::connect(&hub.state, hub.port, MSSBCBS);
    assert_ne!(other.put_token(&token), 200);
    create_namespace(&hub.arm());
    create_event_hub(&hub.arm(), "telemetry", 4);
    let refused = amqp.open_link(link(2, Role::Sender, "writer", "telemetry"));
    assert_eq!(
        refused.unwrap_err().condition,
        ErrorCondition::from(AmqpError::UnauthorizedAccess)
    );
}

/// A signature for one partition opens a link to that partition only, and deleting the event hub
/// ends the link.
#[test]
fn a_link_is_limited_to_its_signature_and_ends_with_its_event_hub_over_amqp() {
    let hub = Hub::start("event-hubs-scope");
    let mut amqp = Amqp::connect(&hub.state, hub.port, MSSBCBS);
    let token = signature(&format!("sb://{HOST}/telemetry/Partitions/1"), &hub.key);
    assert_eq!(amqp.put_token(&token), 200);
    amqp.attach(0, Role::Sender, "writer", "telemetry/Partitions/1");
    let refused = amqp.open_link(link(1, Role::Sender, "writer", "telemetry"));
    assert_eq!(
        refused.unwrap_err().condition,
        ErrorCondition::from(AmqpError::UnauthorizedAccess)
    );
    let (status, _) = hub
        .arm()
        .send("DELETE", &path("/eventhubs/telemetry"), &Value::Null);
    assert_eq!(status, 200);
    assert_eq!(
        amqp.detached().condition,
        ErrorCondition::from(AmqpError::NotFound)
    );
}
