//! The HTTP tests of the `service-bus` service. The service registry lists this file among the
//! service's paths, so its build adds its tests here without changing the shared list of test
//! modules in `main.rs`.
//!
//! Resource Manager creates a Service Bus namespace and its queues, and lists the keys of the
//! namespace's `RootManageSharedAccessKey` rule, as the pinned specification of
//! `Microsoft.ServiceBus` at api-version 2026-01-01 describes them. The acceptance suite in
//! `tests/acceptance/service-bus` drives the AMQP listener with the released .NET client.

use std::net::TcpStream;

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
const GROUP: &str = "bus-group";
const VERSION: &str = "2026-01-01";
const NAMESPACE: &str = "fixturebus";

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

    /// Sends a request with the token, and returns its status, JSON body, and the addresses in
    /// its `Azure-AsyncOperation` and `Location` headers.
    fn exchange(
        &self,
        method: &str,
        path: &str,
        body: &Value,
    ) -> (u16, Value, [Option<String>; 2]) {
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
        let addresses =
            ["azure-asyncoperation", "location"].map(|name| answer.header(name).map(str::to_owned));
        (
            answer.status,
            serde_json::from_str(&answer.body).unwrap_or_default(),
            addresses,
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
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.ServiceBus/namespaces/{NAMESPACE}{rest}?api-version={VERSION}"
    )
}

/// Creates [`NAMESPACE`] and follows the operation that creates it to its end.
fn create_namespace(arm: &Arm<'_>) {
    let (status, body, addresses) = arm.exchange(
        "PUT",
        &path(""),
        &json!({"location": "westus", "sku": {"name": "Standard"}}),
    );
    assert_eq!(status, 201, "{body}");
    assert_generated_properties(&body);
    let [polling, location] = addresses.map(|address| {
        let address = address.expect("an operation address");
        address[address.find("/subscriptions/").expect("a path")..].to_owned()
    });
    assert_eq!(polling, format!("{location}&isAsyncHeader=true"));
    let id = location
        .split("/namespaceOperationResults/")
        .nth(1)
        .and_then(|rest| rest.split('?').next())
        .expect("an operation ID");
    assert!(
        id.len() == 36
            && id.char_indices().all(|(at, c)| match at {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_hexdigit(),
            }),
        "the operation ID {id} isn't a GUID"
    );
    let (status, polled) = arm.send("GET", &polling, &Value::Null);
    assert_eq!(status, 200, "{polled}");
    assert_eq!(polled, json!({"name": id, "status": "Succeeded"}));
    let (status, polled) = arm.send("GET", &location, &Value::Null);
    assert_eq!(status, 200, "{polled}");
    assert_eq!(polled["status"], "Succeeded");
    assert_eq!(polled["name"], NAMESPACE);
    assert_generated_properties(&polled);
}

/// Asserts that a namespace body holds its read-only generated properties: `createdAt` and
/// `updatedAt` as UTC date-times, `metricId` as the subscription and the namespace's name, and the
/// namespace's HTTPS address in `serviceBusEndpoint`.
fn assert_generated_properties(namespace: &Value) {
    let properties = &namespace["properties"];
    for field in ["createdAt", "updatedAt"] {
        let text = properties[field].as_str().unwrap_or_default();
        let bytes = text.as_bytes();
        assert!(
            bytes.len() == 20
                && bytes.iter().enumerate().all(|(at, byte)| match at {
                    4 | 7 => *byte == b'-',
                    10 => *byte == b'T',
                    13 | 16 => *byte == b':',
                    19 => *byte == b'Z',
                    _ => byte.is_ascii_digit(),
                }),
            "{field} isn't a UTC date-time: {namespace}"
        );
    }
    assert_eq!(
        properties["metricId"],
        format!("{SUBSCRIPTION}:{NAMESPACE}"),
        "{namespace}"
    );
    let endpoint = properties["serviceBusEndpoint"]
        .as_str()
        .unwrap_or_default();
    assert!(
        endpoint.starts_with(&format!("https://{NAMESPACE}.")) && endpoint.ends_with(":443/"),
        "{namespace}"
    );
}

// covers: service-bus Namespaces_CreateOrUpdate
// covers: service-bus Namespaces_Get
#[test]
fn a_namespace_is_created_by_a_long_running_operation() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    let (status, _) = arm.send("GET", &path(""), &Value::Null);
    assert_eq!(status, 404);
    create_namespace(&arm);
    let (status, namespace) = arm.send("GET", &path(""), &Value::Null);
    assert_eq!(status, 200, "{namespace}");
    assert_eq!(namespace["type"], "Microsoft.ServiceBus/Namespaces");
    assert_eq!(namespace["sku"]["name"], "Standard");
    assert_eq!(namespace["properties"]["provisioningState"], "Succeeded");
    assert_generated_properties(&namespace);
    let (status, updated) = arm.send(
        "PUT",
        &path(""),
        &json!({"location": "westus", "sku": {"name": "Basic"}}),
    );
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["sku"]["name"], "Basic");
    assert_eq!(
        updated["properties"]["createdAt"],
        namespace["properties"]["createdAt"]
    );
    assert_generated_properties(&updated);
    let (status, refused) = arm.send(
        "GET",
        &path("").replace(VERSION, "2017-04-01"),
        &Value::Null,
    );
    assert_eq!(status, 400);
    assert_eq!(refused["error"]["code"], "UnsupportedApiVersion");
}

// covers: service-bus Namespaces_GetAuthorizationRule
// covers: service-bus Namespaces_ListKeys
#[test]
fn the_root_rule_lists_generated_keys_and_connection_strings() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, rule) = arm.send(
        "GET",
        &path("/AuthorizationRules/RootManageSharedAccessKey"),
        &Value::Null,
    );
    assert_eq!(status, 200, "{rule}");
    assert_eq!(
        rule["properties"]["rights"],
        json!(["Listen", "Manage", "Send"])
    );
    let (status, keys) = arm.send(
        "POST",
        &path("/AuthorizationRules/RootManageSharedAccessKey/listKeys"),
        &Value::Null,
    );
    assert_eq!(status, 200, "{keys}");
    let primary = keys["primaryKey"].as_str().expect("a primary key");
    let secondary = keys["secondaryKey"].as_str().expect("a secondary key");
    assert_eq!(primary.len(), 44);
    assert_ne!(primary, secondary);
    let connection = keys["primaryConnectionString"]
        .as_str()
        .expect("a connection string");
    assert!(
        connection.starts_with(&format!("Endpoint=sb://{NAMESPACE}.")),
        "{connection}"
    );
    assert!(
        connection.ends_with(&format!(
            "/;SharedAccessKeyName=RootManageSharedAccessKey;SharedAccessKey={primary}"
        )),
        "{connection}"
    );
    let (status, _) = arm.send(
        "POST",
        &path("/AuthorizationRules/OtherRule/listKeys"),
        &Value::Null,
    );
    assert_eq!(status, 404);
}

/// Under a wildcard origin, a connection string names a host that a client trusting only the
/// installation root reaches, so the client needs no other address. The listener there accepts the
/// SASL mechanisms of the released clients: MSSBCBS for .NET, and ANONYMOUS for Python.
#[test]
fn a_wildcard_origin_serves_the_host_name_in_a_connection_string() {
    let state = StateHome::new("service-bus-wildcard");
    let server = Instance::start_with(
        BIN,
        &[
            "--service-bus-origin",
            "amqps://*.service-bus.azure-double.localhost:0",
        ],
        &[state.variable()],
    );
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, keys) = arm.send(
        "POST",
        &path("/AuthorizationRules/RootManageSharedAccessKey/listKeys"),
        &Value::Null,
    );
    assert_eq!(status, 200, "{keys}");
    let host = keys["primaryConnectionString"]
        .as_str()
        .and_then(|connection| connection.strip_prefix("Endpoint=sb://"))
        .and_then(|rest| rest.split_once("/;"))
        .map(|(host, _)| host.to_owned())
        .expect("an endpoint");
    assert_eq!(
        host,
        format!("{NAMESPACE}.service-bus.azure-double.localhost")
    );

    let port = server
        .endpoint("serviceBus")
        .strip_prefix("amqps://*.service-bus.azure-double.localhost:")
        .and_then(|port| port.trim_end_matches('/').parse::<u16>().ok())
        .expect("the wildcard origin with its port");
    for mechanism in ["MSSBCBS", "ANONYMOUS"] {
        let name = ServerName::try_from(host.clone()).expect("a server name");
        let mut connection =
            ClientConnection::new(client(&export_root(BIN, &state)), name).expect("a TLS client");
        let mut socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
        socket
            .set_read_timeout(Some(HANG_LIMIT))
            .expect("the timeout is valid");
        while connection.is_handshaking() {
            connection
                .complete_io(&mut socket)
                .expect("the certificate covers the namespace's host name");
        }
        let mut stream = StreamOwned::new(connection, socket);
        amqp_client::sign_in(&mut stream, &host, mechanism);
    }
}

// covers: service-bus Queues_CreateOrUpdate
// covers: service-bus Queues_Get
// covers: service-bus Queues_ListByNamespace
// covers: service-bus Queues_Delete
#[test]
fn queues_are_created_read_listed_and_deleted() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, _) = arm.send("PUT", &path("/queues/orders"), &json!({"properties": {}}));
    assert_eq!(status, 200);
    let (status, queue) = arm.send(
        "PUT",
        &path("/queues/short"),
        &json!({"properties": {"lockDuration": "PT5S", "maxDeliveryCount": 3}}),
    );
    assert_eq!(status, 200, "{queue}");
    assert_eq!(queue["properties"]["lockDuration"], "PT5S");
    let (status, queue) = arm.send("GET", &path("/queues/orders"), &Value::Null);
    assert_eq!(status, 200, "{queue}");
    assert_eq!(queue["properties"]["lockDuration"], "PT1M");
    assert_eq!(queue["properties"]["maxDeliveryCount"], 10);
    let (status, listed) = arm.send("GET", &path("/queues"), &Value::Null);
    assert_eq!(status, 200, "{listed}");
    let names: Vec<_> = listed["value"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|queue| queue["name"].clone())
        .collect();
    assert_eq!(names, [json!("orders"), json!("short")]);
    let (status, _) = arm.send("DELETE", &path("/queues/orders"), &Value::Null);
    assert_eq!(status, 200);
    let (status, _) = arm.send("GET", &path("/queues/orders"), &Value::Null);
    assert_eq!(status, 404);
    let (status, refused) = arm.send(
        "PUT",
        &path("/queues/bad"),
        &json!({"properties": {"lockDuration": "five seconds"}}),
    );
    assert_eq!(status, 400, "{refused}");
}

/// The service list advertises only the types the resource inventory holds: with a namespace and a
/// queue in it, Service Bus lists its namespaces with a count of one and no queue type, and
/// `resource list` of the namespace type holds the namespace and not the queue.
#[test]
fn the_inventory_counts_the_namespace_and_advertises_no_child_type() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, queue) = arm.send("PUT", &path("/queues/orders"), &json!({"properties": {}}));
    assert_eq!(status, 200, "{queue}");

    let services = server
        .call("GET", "/api/management/services", None, None)
        .json();
    let bus = services
        .as_array()
        .expect("a list")
        .iter()
        .find(|service| service["name"] == "service-bus")
        .unwrap_or_else(|| panic!("service-bus is listed: {services}"));
    assert_eq!(
        bus["resourceTypes"],
        json!([{"type": "Microsoft.ServiceBus/namespaces", "count": 1}])
    );
    let listed = server.call(
        "GET",
        "/api/management/resources?type=Microsoft.ServiceBus%2Fnamespaces",
        None,
        None,
    );
    assert_eq!(listed.status, 200, "{}", listed.text());
    let ids: Vec<Value> = listed
        .json()
        .as_array()
        .expect("a list")
        .iter()
        .map(|resource| resource["id"].clone())
        .collect();
    assert_eq!(
        ids,
        [json!(format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.ServiceBus/namespaces/{NAMESPACE}"
        ))]
    );
}

/// Asserts that Resource Manager answers a PUT of `body` at `path` with `status` and a message that
/// contains `named`.
fn assert_refused(arm: &Arm<'_>, path: &str, body: &Value, status: u16, named: &str) {
    let (answered, refused) = arm.send("PUT", path, body);
    assert_eq!(answered, status, "{body}: {refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains(named), "{body}: {refused}");
}

#[test]
fn a_queue_setting_without_behavior_is_refused_by_name() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let queue = path("/queues/orders");
    for (name, value) in [
        ("requiresSession", json!(true)),
        ("defaultMessageTimeToLive", json!("PT10S")),
        ("autoDeleteOnIdle", json!("PT5M")),
        ("status", json!("SendDisabled")),
        ("forwardTo", json!("other")),
        ("userMetadata", json!("note")),
        ("notAProperty", json!(1)),
    ] {
        assert_refused(
            &arm,
            &queue,
            &json!({"properties": {name: value}}),
            501,
            name,
        );
    }
    for value in [
        json!("PT5M1S"),
        json!("P9999999999D"),
        json!("soon"),
        json!(30),
    ] {
        let body = json!({"properties": {"lockDuration": value}});
        assert_refused(&arm, &queue, &body, 400, "lockDuration");
    }
    for name in ["a%2Fb", "%24management"] {
        let queue = path(&format!("/queues/{name}"));
        assert_refused(&arm, &queue, &json!({}), 501, "Queues_CreateOrUpdate");
    }
    let (status, _) = arm.send("GET", &queue, &Value::Null);
    assert_eq!(status, 404);
    let defaults = json!({"properties": {
        "lockDuration": "PT5M",
        "maxDeliveryCount": null,
        "requiresSession": false,
        "requiresDuplicateDetection": false,
        "defaultMessageTimeToLive": "P10675199DT2H48M5.4775807S",
        "enableBatchedOperations": true,
        "maxSizeInMegabytes": 1024,
        "status": "Active",
        "forwardTo": null,
        "messageCount": 0
    }});
    let (status, created) = arm.send("PUT", &queue, &defaults);
    assert_eq!(status, 200, "{created}");
    assert_eq!(created["properties"]["lockDuration"], "PT5M");
    let (status, updated) = arm.send("PUT", &queue, &created);
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated, created);
}

#[test]
fn a_namespace_setting_without_behavior_is_refused_by_name() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    let namespace = |rest: Value| {
        let mut body = json!({"location": "westus", "sku": {"name": "Standard"}});
        for (name, value) in rest.as_object().expect("an object") {
            body[name] = value.clone();
        }
        body
    };
    for (rest, named) in [
        (
            json!({"properties": {"disableLocalAuth": true}}),
            "disableLocalAuth",
        ),
        (
            json!({"properties": {"zoneRedundant": true}}),
            "zoneRedundant",
        ),
        (json!({"properties": {"encryption": {}}}), "encryption"),
        (json!({"identity": {"type": "SystemAssigned"}}), "identity"),
        (
            json!({"sku": {"name": "Standard", "tier": "Premium"}}),
            "tier",
        ),
    ] {
        assert_refused(&arm, &path(""), &namespace(rest), 501, named);
    }
    let listed = namespace(json!({"properties": [{"zoneRedundant": true}]}));
    assert_refused(&arm, &path(""), &listed, 400, "properties");
    let misnamed = path("").replace(NAMESPACE, "fixture_bus");
    assert_refused(&arm, &misnamed, &namespace(json!({})), 400, "fixture_bus");
    let (status, _) = arm.send("GET", &path(""), &Value::Null);
    assert_eq!(status, 404);
    let tagged = namespace(json!({
        "tags": {"team": "orders"},
        "properties": {"disableLocalAuth": false, "minimumTlsVersion": "1.2"}
    }));
    let (status, created) = arm.send("PUT", &path(""), &tagged);
    assert_eq!(status, 201, "{created}");
    let (status, read) = arm.send("GET", &path(""), &Value::Null);
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["tags"], json!({"team": "orders"}));
    let (status, updated) = arm.send("PUT", &path(""), &read);
    assert_eq!(status, 200, "{updated}");
    let moved = namespace(json!({"location": "eastus"}));
    assert_refused(&arm, &path(""), &moved, 409, "westus");
    let queue = json!({"properties": "PT30S"});
    assert_refused(&arm, &path("/queues/orders"), &queue, 400, "properties");
}

#[test]
fn a_queue_keeps_its_dead_lettering_and_duplicate_detection_settings() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let queue = path("/queues/settings");
    let body = json!({"properties": {
        "deadLetteringOnMessageExpiration": true,
        "requiresDuplicateDetection": true,
        "duplicateDetectionHistoryTimeWindow": "PT20S"
    }});
    let (status, created) = arm.send("PUT", &queue, &body);
    assert_eq!(status, 200, "{created}");
    let (status, read) = arm.send("GET", &queue, &Value::Null);
    assert_eq!(status, 200, "{read}");
    for answer in [&created, &read] {
        let properties = &answer["properties"];
        assert_eq!(properties["deadLetteringOnMessageExpiration"], true);
        assert_eq!(properties["requiresDuplicateDetection"], true);
        assert_eq!(properties["duplicateDetectionHistoryTimeWindow"], "PT20S");
    }
    let (status, defaults) = arm.send("PUT", &path("/queues/plain"), &json!({}));
    assert_eq!(status, 200, "{defaults}");
    assert_eq!(defaults["properties"]["requiresDuplicateDetection"], false);
    assert_eq!(
        defaults["properties"]["duplicateDetectionHistoryTimeWindow"],
        "PT10M"
    );
    for window in [json!("PT19S"), json!("P8D"), json!(20)] {
        let body = json!({"properties": {"duplicateDetectionHistoryTimeWindow": window}});
        assert_refused(
            &arm,
            &queue,
            &body,
            400,
            "duplicateDetectionHistoryTimeWindow",
        );
    }
}

#[test]
fn a_queue_takes_a_new_lock_duration_and_delivery_limit_and_refuses_other_changes() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let queue = path("/queues/settings");
    let body = json!({"properties": {"lockDuration": "PT30S", "maxDeliveryCount": 3}});
    let (status, created) = arm.send("PUT", &queue, &body);
    assert_eq!(status, 200, "{created}");
    let (status, again) = arm.send("PUT", &queue, &body);
    assert_eq!(status, 200, "{again}");
    assert_eq!(again, created);
    for (name, value) in [
        ("deadLetteringOnMessageExpiration", json!(true)),
        ("requiresDuplicateDetection", json!(true)),
        ("duplicateDetectionHistoryTimeWindow", json!("PT20S")),
    ] {
        let mut changed = body.clone();
        changed["properties"][name] = value;
        assert_refused(&arm, &queue, &changed, 501, name);
    }
    let (status, read) = arm.send("GET", &queue, &Value::Null);
    assert_eq!(status, 200, "{read}");
    assert_eq!(read, created);
    let mut expected = created;
    for (name, value) in [
        ("lockDuration", json!("PT31S")),
        ("maxDeliveryCount", json!(4)),
    ] {
        let mut changed = json!({"properties": {}});
        for name in ["lockDuration", "maxDeliveryCount"] {
            changed["properties"][name] = expected["properties"][name].clone();
        }
        changed["properties"][name] = value.clone();
        expected["properties"][name] = value;
        let (status, updated) = arm.send("PUT", &queue, &changed);
        assert_eq!(status, 200, "{updated}");
        assert_eq!(updated, expected);
        let (status, read) = arm.send("GET", &queue, &Value::Null);
        assert_eq!(status, 200, "{read}");
        assert_eq!(read, expected);
    }
    // A setting that the request leaves out goes back to its default.
    let (status, reset) = arm.send("PUT", &queue, &json!({"properties": {}}));
    assert_eq!(status, 200, "{reset}");
    assert_eq!(reset["properties"]["lockDuration"], "PT1M");
    assert_eq!(reset["properties"]["maxDeliveryCount"], 10);
}

#[test]
fn a_basic_namespace_refuses_a_queue_with_duplicate_detection() {
    let server = Instance::start(BIN, &["--service-bus-port", "0"]);
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let basic = json!({"location": "westus", "sku": {"name": "Basic"}});
    let (status, updated) = arm.send("PUT", &path(""), &basic);
    assert_eq!(status, 200, "{updated}");
    let body = json!({"properties": {"requiresDuplicateDetection": true}});
    let queue = path("/queues/basic");
    assert_refused(&arm, &queue, &body, 400, "requiresDuplicateDetection");
    let (status, created) = arm.send("PUT", &queue, &json!({}));
    assert_eq!(status, 200, "{created}");
}

mod topics;
