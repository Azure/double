//! The HTTP tests of the `event-grid` service.
//!
//! Each test starts Azure Double with the Event Grid listener, stops its clock at [`START`],
//! imports a tenant that owns one subscription, and gets tokens from the instance's authority for
//! Resource Manager and for Event Grid.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;
use serde_json::{Value, json};

use crate::support::authority::{form, random, send as post};
use crate::support::instance::{Answer, Instance, send, stderr};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const EVENT_GRID_APP: &str = "99999999-9999-4999-8999-999999999999";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const GROUP: &str = "events-group";
const ARM_VERSION: &str = "2025-02-15";
const TOPIC_API: &str = "&api-version=2018-01-01";
const API: &str = "api-version=2024-06-01";
const JSON: &str = "application/json";
const ONE: &str = "application/cloudevents+json; charset=utf-8";
const BATCH: &str = "application/cloudevents-batch+json; charset=utf-8";

/// When each test starts, on the service clock.
const START: &str = "2026-12-27T20:00:00Z";

/// An instance with the Event Grid listener, the resource group [`GROUP`], and tokens for
/// Resource Manager and Event Grid.
struct Fixture {
    server: Instance,
    arm: String,
    events: String,
}

impl Fixture {
    fn new() -> Self {
        let server = Instance::start(BIN, &["--event-grid-port", "0"]);
        let fixture = Self {
            server,
            arm: String::new(),
            events: String::new(),
        };
        fixture.time(&["stop"]);
        fixture.set_clock(START);
        let server = &fixture.server;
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
                        "https://management.azure.com"]},
                {"id": "99999999-0000-4000-8000-999999999999", "appId": EVENT_GRID_APP,
                    "servicePrincipalNames": ["https://eventgrid.azure.net"]}],
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "Events",
                "state": "Enabled"}]
        });
        let imported = server.call(
            "POST",
            "/api/management/tenants",
            None,
            Some(&json!({"document": tenant}).to_string()),
        );
        assert_eq!(imported.status, 200, "{}", imported.text());
        let token = |scope: &str| {
            let issued = post(
                server.endpoint("authority"),
                "POST",
                &format!("/{TENANT}/oauth2/v2.0/token"),
                &form(&[
                    ("grant_type", "client_credentials"),
                    ("client_id", CLIENT),
                    ("client_secret", &secret),
                    ("scope", scope),
                ]),
                &[],
            );
            assert_eq!(issued.status, 200, "{}", issued.body);
            issued.json()["access_token"]
                .as_str()
                .expect("an access token")
                .to_owned()
        };
        let arm = token("https://management.azure.com/.default");
        let events = token("https://eventgrid.azure.net/.default");
        let fixture = Self {
            arm,
            events,
            ..fixture
        };
        fixture.create_group();
        fixture
    }

    fn create_group(&self) {
        let (status, created) = self.arm("PUT", &group_path(), &json!({"location": "westus"}));
        assert_eq!(status, 201, "{created}");
    }

    fn time(&self, args: &[&str]) {
        let output = self.server.run(&[&["time"], args].concat());
        assert!(output.status.success(), "{}", stderr(&output));
    }

    fn set_clock(&self, instant: &str) {
        self.time(&["set", "--instant", instant]);
    }

    /// Reads the events that the custom topic `name` accepted.
    fn accepted(&self, name: &str) -> Answer {
        self.server.call(
            "GET",
            &format!("/api/management/event-grid/subscriptions/{SUBSCRIPTION}/groups/{GROUP}/topics/{name}/events"),
            None,
            None,
        )
    }

    /// The IDs of the events that the custom topic `name` accepted.
    fn accepted_ids(&self, name: &str) -> Vec<String> {
        let listed = self.accepted(name);
        assert_eq!(listed.status, 200, "{}", listed.text());
        listed
            .json()
            .as_array()
            .expect("a list")
            .iter()
            .map(|event| event["id"].as_str().expect("an ID").to_owned())
            .collect()
    }

    /// Sends a Resource Manager request with the token, and returns its status and JSON body.
    fn arm(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let bearer = format!("Bearer {}", self.arm);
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
            &[
                ("Authorization", &bearer),
                ("Accept", "application/json"),
                ("Content-Type", "application/json"),
            ],
        );
        (
            answer.status,
            serde_json::from_str(&answer.body).unwrap_or_default(),
        )
    }

    /// Sends `body` to the Event Grid listener at `path`, which holds the query.
    fn data(&self, path: &str, content_type: &str, auth: (&str, &str), body: &Value) -> Answer {
        send(
            self.server.port("eventGrid"),
            "POST",
            path,
            &[("Content-Type", content_type), auth],
            body.to_string().as_bytes(),
        )
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.events)
    }
}

fn group_path() -> String {
    format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}?api-version=2024-11-01")
}

fn provider_path(kind: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.EventGrid/{kind}"
    )
}

/// The path and query of an absolute URL.
fn path_and_query(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.find('/').map_or("/", |start| &rest[start..])
}

fn event_grid_event(id: &str) -> Value {
    json!({"id": id, "subject": "orders/1", "eventType": "Contoso.Orders.Created",
        "eventTime": "2026-12-27T00:00:00Z", "dataVersion": "1.0", "data": {"order": id}})
}

fn cloud_event(id: &str) -> Value {
    json!({"id": id, "source": "/contoso/orders", "type": "Contoso.Orders.Created",
        "specversion": "1.0", "data": {"order": id}})
}

/// Creates the custom topic `name` for `schema`, and returns its endpoint's path and query and
/// its first key.
fn create_topic(fixture: &Fixture, name: &str, schema: &str) -> (String, String) {
    let path = format!(
        "{}/{name}?api-version={ARM_VERSION}",
        provider_path("topics")
    );
    let (status, created) = fixture.arm(
        "PUT",
        &path,
        &json!({"location": "westus", "properties": {"inputSchema": schema}}),
    );
    assert_eq!(status, 201, "{created}");
    assert_eq!(created["type"], "Microsoft.EventGrid/topics");
    assert_eq!(created["properties"]["inputSchema"], schema);
    assert_eq!(created["properties"]["provisioningState"], "Succeeded");
    let (status, read) = fixture.arm("GET", &path, &Value::Null);
    assert_eq!(status, 200, "{read}");
    let endpoint = read["properties"]["endpoint"]
        .as_str()
        .expect("an endpoint");
    assert!(endpoint.contains("/api/events?"), "{endpoint}");
    let keys_path = format!(
        "{}/{name}/listKeys?api-version={ARM_VERSION}",
        provider_path("topics")
    );
    let (status, keys) = fixture.arm("POST", &keys_path, &Value::Null);
    assert_eq!(status, 200, "{keys}");
    let key = keys["key1"].as_str().expect("key1").to_owned();
    assert_ne!(keys["key2"], "");
    assert!(keys["key2"].is_string(), "{keys}");
    assert_ne!(keys["key1"], keys["key2"]);
    (path_and_query(endpoint).to_owned(), key)
}

/// Checks the status and the code of an error, and that it has a message.
fn assert_refused(answer: &Answer, status: u16, code: &str) {
    let text = answer.text();
    assert_eq!(answer.status, status, "{text}");
    let error = &answer.json()["error"];
    assert_eq!(error["code"], code, "{text}");
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty()),
        "{text}"
    );
}

/// Checks that an error is a `501` whose message names `setting`.
fn assert_unserved((status, body): &(u16, Value), setting: &str) {
    assert_arm_refused(&(*status, body.clone()), 501, "NotImplemented");
    let message = body["error"]["message"].as_str().expect("a message");
    assert!(message.contains(setting), "{setting}: {message}");
}

/// Checks the status and the code of a Resource Manager error.
fn assert_arm_refused((status, body): &(u16, Value), expected: u16, code: &str) {
    assert_eq!(
        (*status, &body["error"]["code"]),
        (expected, &json!(code)),
        "{body}"
    );
}

/// Percent-encodes every byte that isn't a letter or a digit.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// A shared access signature for `resource` that ends at `expiration`, made with `key`.
fn signature(resource: &str, expiration: &str, key: &str) -> String {
    let unsigned = format!("r={}&e={}", encode(resource), encode(expiration));
    let key = STANDARD.decode(key).expect("a base64 key");
    let signed = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, &key),
        unsigned.as_bytes(),
    );
    format!("{unsigned}&s={}", encode(&STANDARD.encode(signed)))
}

// covers: event-grid Topics_CreateOrUpdate
// covers: event-grid Topics_Get
// covers: event-grid Topics_ListSharedAccessKeys
// covers: event-grid PublishEventGridEvents
// covers: event-grid PublishCloudEventEvents
#[test]
fn custom_topics_keep_events_in_their_input_schema_sent_with_a_key_or_a_token() {
    let fixture = Fixture::new();
    let (grid, grid_key) = create_topic(&fixture, "orders", "EventGridSchema");
    let (cloud, cloud_key) = create_topic(&fixture, "orders-cloud", "CloudEventSchemaV1_0");
    let bearer = fixture.bearer();

    let batch = json!([event_grid_event("1"), event_grid_event("2")]);
    let answer = fixture.data(
        &format!("{grid}{TOPIC_API}"),
        JSON,
        ("aeg-sas-key", &grid_key),
        &batch,
    );
    assert_eq!((answer.status, answer.body.as_slice()), (200, &b""[..]));
    assert_eq!(answer.header("api-supported-versions"), Some("2018-01-01"));
    let answer = fixture.data(
        &format!("{grid}{TOPIC_API}"),
        JSON,
        ("Authorization", &bearer),
        &json!([event_grid_event("3")]),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let answer = fixture.data(
        &format!("{cloud}{TOPIC_API}"),
        BATCH,
        ("aeg-sas-key", &cloud_key),
        &json!([cloud_event("4"), cloud_event("5")]),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let answer = fixture.data(
        &format!("{cloud}{TOPIC_API}"),
        ONE,
        ("Authorization", &bearer),
        &cloud_event("6"),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());

    assert_eq!(fixture.accepted_ids("orders"), ["1", "2", "3"]);
    assert_eq!(fixture.accepted_ids("orders-cloud"), ["4", "5", "6"]);
    let first = &fixture.accepted("orders").json()[0];
    let mut stamped = event_grid_event("1");
    let id = format!("{}/orders", provider_path("topics"));
    stamped["topic"] = json!(id);
    stamped["metadataVersion"] = json!("1");
    assert_eq!(first["event"], stamped);
    assert_eq!(first["type"], "Contoso.Orders.Created");
    assert!(
        first["acceptedAt"]
            .as_str()
            .expect("a time")
            .starts_with("2026-12-27T20:00:00"),
        "{first}"
    );
    assert_eq!(fixture.accepted("absent").status, 404);
}

#[test]
fn a_publish_that_a_topic_refuses_stores_nothing() {
    let fixture = Fixture::new();
    let (grid, grid_key) = create_topic(&fixture, "orders", "EventGridSchema");
    let (cloud, cloud_key) = create_topic(&fixture, "orders-cloud", "CloudEventSchemaV1_0");
    let grid_url = format!("{grid}{TOPIC_API}");
    let cloud_url = format!("{cloud}{TOPIC_API}");
    let grid_auth = ("aeg-sas-key", grid_key.as_str());
    let cloud_auth = ("aeg-sas-key", cloud_key.as_str());
    let good = json!([event_grid_event("1")]);

    let arm_token = format!("Bearer {}", fixture.arm);
    let wrong = STANDARD.encode(random());
    for auth in [
        ("aeg-sas-key", cloud_key.as_str()),
        ("aeg-sas-key", wrong.as_str()),
        ("aeg-sas-key", ""),
        ("aeg-sas-token", "r=x"),
        ("Authorization", "Bearer x"),
        ("Authorization", arm_token.as_str()),
        ("x-none", "no credential"),
    ] {
        assert_refused(
            &fixture.data(&grid_url, JSON, auth, &good),
            401,
            "Unauthorized",
        );
    }

    let mut untyped = event_grid_event("1");
    untyped["eventType"] = json!(7);
    let mut old = cloud_event("1");
    old["specversion"] = json!("0.3");
    let mut unnamed = cloud_event("");
    unnamed["source"] = json!("/contoso");
    for (url, media, auth, body) in [
        (&cloud_url, JSON, cloud_auth, &good),
        (&grid_url, BATCH, grid_auth, &json!([cloud_event("1")])),
        (&grid_url, JSON, grid_auth, &json!([cloud_event("1")])),
        (&grid_url, JSON, grid_auth, &event_grid_event("1")),
        (
            &grid_url,
            JSON,
            grid_auth,
            &json!([event_grid_event("1"), untyped]),
        ),
        (&grid_url, JSON, grid_auth, &json!([null])),
        (&cloud_url, ONE, cloud_auth, &json!([cloud_event("1")])),
        (&cloud_url, BATCH, cloud_auth, &cloud_event("1")),
        (&cloud_url, ONE, cloud_auth, &old),
        (&cloud_url, ONE, cloud_auth, &unnamed),
    ] {
        assert_refused(&fixture.data(url, media, auth, body), 400, "BadRequest");
    }
    let port = fixture.server.port("eventGrid");
    let broken = send(
        port,
        "POST",
        &grid_url,
        &[("Content-Type", JSON), grid_auth],
        b"[{",
    );
    assert_refused(&broken, 400, "BadRequest");
    let binary = [
        ("Content-Type", "text/plain"),
        cloud_auth,
        ("ce-specversion", "1.0"),
    ];
    let binary = send(port, "POST", &cloud_url, &binary, b"hello");
    assert_refused(&binary, 501, "NotImplemented");
    assert!(
        binary.text().contains("binary content mode"),
        "{}",
        binary.text()
    );

    let many = Value::Array(vec![event_grid_event("1"); 5_001]);
    assert_refused(
        &fixture.data(&grid_url, JSON, grid_auth, &many),
        413,
        "PayloadTooLarge",
    );
    let mut large = event_grid_event("1");
    large["data"] = json!("x".repeat(1_048_576));
    assert_refused(
        &fixture.data(&grid_url, JSON, grid_auth, &json!([large])),
        413,
        "PayloadTooLarge",
    );

    let old = format!("{grid}&api-version=2017-01-01");
    assert_refused(
        &fixture.data(&old, JSON, grid_auth, &good),
        400,
        "BadRequest",
    );
    let nowhere = "/api/events?api-version=2018-01-01";
    assert_refused(
        &fixture.data(nowhere, JSON, grid_auth, &good),
        404,
        "NotFound",
    );

    assert_eq!(fixture.accepted_ids("orders"), Vec::<String>::new());
    assert_eq!(fixture.accepted_ids("orders-cloud"), Vec::<String>::new());
}

#[test]
fn a_shared_access_signature_publishes_until_it_ends() {
    let fixture = Fixture::new();
    let (orders, key) = create_topic(&fixture, "orders", "EventGridSchema");
    let (other, _) = create_topic(&fixture, "other", "EventGridSchema");
    let url = format!("{orders}{TOPIC_API}");
    let body = json!([event_grid_event("1")]);
    let resource = format!("https://localhost:7411{orders}");
    let publish = |token: &str| fixture.data(&url, JSON, ("aeg-sas-token", token), &body);

    let token = signature(&resource, "12/27/2026 9:00:00 PM +00:00", &key);
    assert_eq!(publish(&token).status, 200);
    let python = signature(
        &format!("{resource}?apiVersion=2018-01-01"),
        "2026-12-27 21:00:00+00:00",
        &key,
    );
    assert_eq!(publish(&python).status, 200);

    let ended = signature(&resource, "12/27/2026 8:00:00 PM +00:00", &key);
    assert_refused(&publish(&ended), 401, "Unauthorized");
    let elsewhere = signature(
        &format!("https://localhost:7411{other}"),
        "12/27/2026 9:00:00 PM +00:00",
        &key,
    );
    assert_refused(&publish(&elsewhere), 401, "Unauthorized");
    let forged = signature(
        &resource,
        "12/27/2026 9:00:00 PM +00:00",
        &STANDARD.encode("another key"),
    );
    assert_refused(&publish(&forged), 401, "Unauthorized");

    // Nothing added after the signature counts.
    let later = encode("12/27/2099 9:00:00 PM +00:00");
    assert_refused(&publish(&format!("{ended}&e={later}")), 401, "Unauthorized");
    let here = encode(&resource);
    assert_refused(
        &publish(&format!("{elsewhere}&r={here}")),
        401,
        "Unauthorized",
    );

    fixture.set_clock("2026-12-27T20:59:59Z");
    assert_eq!(publish(&token).status, 200);
    fixture.set_clock("2026-12-27T21:00:00Z");
    assert_refused(&publish(&token), 401, "Unauthorized");
    assert_eq!(fixture.accepted_ids("orders"), ["1", "1", "1"]);
}

#[test]
fn a_topic_keeps_its_keys_and_events_when_it_is_updated_and_holds_its_group() {
    let fixture = Fixture::new();
    let (endpoint, key) = create_topic(&fixture, "kept", "EventGridSchema");
    let url = format!("{endpoint}{TOPIC_API}");
    let body = json!([event_grid_event("1")]);
    assert_eq!(
        fixture
            .data(&url, JSON, ("aeg-sas-key", &key), &body)
            .status,
        200
    );

    let path = format!("{}?api-version={ARM_VERSION}", provider_path("topics/kept"));
    let update = json!({"location": "westus", "tags": {"team": "orders"}});
    let (status, updated) = fixture.arm("PUT", &path, &update);
    assert_eq!(status, 201, "{updated}");
    assert_eq!(updated["tags"], json!({"team": "orders"}));
    let keys = format!(
        "{}?api-version={ARM_VERSION}",
        provider_path("topics/kept/listKeys")
    );
    assert_eq!(fixture.arm("POST", &keys, &Value::Null).1["key1"], key);
    assert_eq!(fixture.accepted_ids("kept"), ["1"]);

    assert_arm_refused(
        &fixture.arm("DELETE", &group_path(), &Value::Null),
        501,
        "NotImplemented",
    );
}

#[test]
fn resource_manager_refuses_what_a_topic_or_namespace_cant_honor() {
    let fixture = Fixture::new();
    create_topic(&fixture, "orders", "EventGridSchema");
    let west = json!({"location": "westus"});
    let with = |properties: Value| json!({"location": "westus", "properties": properties});

    for (path, body, setting) in [
        (
            "topics/custom",
            with(json!({"inputSchema": "CustomEventSchema"})),
            "CustomEventSchema",
        ),
        (
            "topics/custom",
            with(json!({"publicNetworkAccess": "Disabled"})),
            "publicNetworkAccess",
        ),
        (
            "topics/orders",
            with(json!({"inputSchema": "CloudEventSchemaV1_0"})),
            "inputSchema",
        ),
        ("topics/orders", json!({"location": "eastus"}), "eastus"),
        (
            "namespaces/custom",
            with(json!({"topicSpacesConfiguration": {"state": "Enabled"}})),
            "topicSpacesConfiguration",
        ),
        (
            "namespaces/custom",
            json!({"location": "westus", "sku": {"name": "Basic"}}),
            "Basic",
        ),
    ] {
        assert_unserved(&put(&fixture, path, &body), setting);
    }
    for (path, body, status, code) in [
        (
            "topics/custom",
            with(json!({"inputSchema": 1})),
            400,
            "InvalidRequestContent",
        ),
        (
            "topics/custom",
            json!({"location": 1}),
            400,
            "InvalidRequestContent",
        ),
        ("topics/custom", json!({}), 400, "InvalidRequestContent"),
        ("topics/custom", json!([]), 400, "InvalidRequestContent"),
        (
            "topics/custom",
            json!({"location": "westus", "tags": {"a": 1}}),
            400,
            "InvalidRequestContent",
        ),
        (
            "topics/custom",
            json!({"location": "westus", "name": "other"}),
            400,
            "InvalidRequestContent",
        ),
        ("topics/ab", west.clone(), 400, "InvalidRequestContent"),
        (
            "topics/under_score",
            west.clone(),
            400,
            "InvalidRequestContent",
        ),
        (
            "namespaces/absent/topics/orders",
            json!({"properties": {}}),
            404,
            "ResourceNotFound",
        ),
    ] {
        let answer = put(&fixture, path, &body);
        assert_eq!(
            (answer.0, &answer.1["error"]["code"]),
            (status, &json!(code)),
            "{path} {body}: {}",
            answer.1
        );
    }
}

#[test]
fn resource_manager_refuses_an_unknown_version_and_a_missing_topic() {
    let fixture = Fixture::new();
    create_topic(&fixture, "orders", "EventGridSchema");
    let old = format!("{}?api-version=2020-06-01", provider_path("topics/orders"));
    assert_arm_refused(
        &fixture.arm("GET", &old, &Value::Null),
        400,
        "UnsupportedApiVersion",
    );
    let missing = format!(
        "{}?api-version={ARM_VERSION}",
        provider_path("topics/missing")
    );
    assert_arm_refused(
        &fixture.arm("GET", &missing, &Value::Null),
        404,
        "ResourceNotFound",
    );
}

/// Writes a resource under the provider, with the version these tests use.
fn put(fixture: &Fixture, path: &str, body: &Value) -> (u16, Value) {
    fixture.arm(
        "PUT",
        &format!("{}?api-version={ARM_VERSION}", provider_path(path)),
        body,
    )
}

#[test]
fn resource_manager_refuses_queue_settings_out_of_range() {
    let fixture = Fixture::new();
    let (status, created) = put(
        &fixture,
        "namespaces/contoso",
        &json!({"location": "westus"}),
    );
    assert_eq!(status, 201, "{created}");
    let queue = |properties: Value| json!({"properties": {"deliveryConfiguration": {"deliveryMode": "Queue", "queue": properties}}});
    let subscription = "namespaces/contoso/topics/orders/eventSubscriptions/workers";
    assert_arm_refused(
        &put(&fixture, subscription, &queue(json!({}))),
        404,
        "ResourceNotFound",
    );
    for (body, status) in [
        (json!({"eventRetentionInDays": 8}), 400),
        (json!({"eventRetentionInDays": "1"}), 400),
        (json!({"eventRetentionInDays": 1}), 201),
    ] {
        let answer = put(
            &fixture,
            "namespaces/contoso/topics/orders",
            &json!({"properties": body}),
        );
        assert_eq!(answer.0, status, "{}", answer.1);
    }
    for body in [
        queue(json!({"receiveLockDurationInSeconds": 59})),
        queue(json!({"receiveLockDurationInSeconds": 301})),
        queue(json!({"maxDeliveryCount": 0})),
        queue(json!({"maxDeliveryCount": 11})),
        queue(json!({"maxDeliveryCount": 1.5})),
        queue(json!({"eventTimeToLive": "P2D"})),
        queue(json!({"eventTimeToLive": "soon"})),
    ] {
        assert_arm_refused(
            &put(&fixture, subscription, &body),
            400,
            "InvalidRequestContent",
        );
    }
    let push = json!({"properties": {"deliveryConfiguration": {"deliveryMode": "Push"}}});
    assert_unserved(&put(&fixture, subscription, &push), "deliveryMode");
}

#[test]
fn an_encoded_slash_in_a_name_reaches_no_other_resource() {
    let fixture = Fixture::new();
    let queue = Queue::new(&fixture, &json!({}));
    let hidden = "orders%2FeventSubscriptions%2Fworkers";
    assert_refused(
        &queue.post(&format!("{hidden}:publish"), "", ONE, &cloud_event("x")),
        404,
        "NotFound",
    );
    let namespace = "namespaces/contoso";
    let body = json!({"properties": {"deliveryConfiguration": {"deliveryMode": "Queue"}}});
    assert_arm_refused(
        &put(
            &fixture,
            &format!("{namespace}/topics/{hidden}/eventSubscriptions/nested"),
            &body,
        ),
        404,
        "ResourceNotFound",
    );
    assert_arm_refused(
        &put(
            &fixture,
            &format!("{namespace}/topics/{hidden}"),
            &json!({"properties": {}}),
        ),
        400,
        "InvalidRequestContent",
    );
    assert_arm_refused(
        &put(
            &fixture,
            "topics/contoso%2Ftopics%2Forders",
            &json!({"location": "westus"}),
        ),
        400,
        "InvalidRequestContent",
    );
    assert_eq!(queue.receive("workers", 10), []);
}

#[test]
fn a_topic_refuses_an_event_grid_event_with_a_member_it_cant_take() {
    let fixture = Fixture::new();
    let (endpoint, key) = create_topic(&fixture, "orders", "EventGridSchema");
    let url = format!("{endpoint}{TOPIC_API}");
    let auth = ("aeg-sas-key", key.as_str());
    let mut without_data = event_grid_event("1");
    without_data
        .as_object_mut()
        .expect("an event")
        .remove("data");
    let with = |member: &str, value: Value| {
        let mut event = event_grid_event("1");
        event[member] = value;
        json!([event_grid_event("0"), event])
    };
    let another_topic = format!("{}/orders-cloud", provider_path("topics"));
    for body in [
        json!([without_data]),
        with("topic", json!(another_topic)),
        with("topic", json!("")),
        with("topic", json!(1)),
        with("metadataVersion", json!("2")),
        with("metadataVersion", json!(1)),
        with("dataVersion", json!(1)),
        with("id", Value::Null),
    ] {
        assert_refused(&fixture.data(&url, JSON, auth, &body), 400, "BadRequest");
    }
    assert_eq!(fixture.accepted("orders").json(), json!([]));
}

#[test]
fn an_event_grid_event_may_leave_out_its_data_version_and_have_empty_members() {
    let fixture = Fixture::new();
    let (endpoint, key) = create_topic(&fixture, "orders", "EventGridSchema");
    let id = format!("{}/orders", provider_path("topics"));
    let sent = json!({"id": "", "subject": "", "eventType": "", "eventTime": "", "data": null,
        "topic": id, "metadataVersion": "1"});
    let answer = fixture.data(
        &format!("{endpoint}{TOPIC_API}"),
        JSON,
        ("aeg-sas-key", &key),
        &json!([sent]),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let mut kept = sent;
    kept["dataVersion"] = json!("");
    assert_eq!(fixture.accepted("orders").json()[0]["event"], kept);
}

/// A namespace with the topic `orders` and one event subscription, `workers`.
struct Queue<'a> {
    fixture: &'a Fixture,
    base: String,
}

impl<'a> Queue<'a> {
    fn new(fixture: &'a Fixture, settings: &Value) -> Self {
        let put = |path: &str, body: &Value| {
            let path = format!("{}?api-version={ARM_VERSION}", provider_path(path));
            let (status, created) = fixture.arm("PUT", &path, body);
            assert_eq!(status, 201, "{created}");
            assert_eq!(
                created["properties"]["provisioningState"], "Succeeded",
                "{created}"
            );
            created
        };
        let namespace = put("namespaces/contoso", &json!({"location": "westus"}));
        let hostname = namespace["properties"]["topicsConfiguration"]["hostname"]
            .as_str()
            .expect("a hostname");
        let base = hostname[hostname.find('/').expect("a path")..].to_owned();
        let topic = put(
            "namespaces/contoso/topics/orders",
            &json!({"properties": {}}),
        );
        assert_eq!(topic["type"], "Microsoft.EventGrid/namespaces/topics");
        assert_eq!(topic["properties"]["inputSchema"], "CloudEventSchemaV1_0");
        let queue = Self { fixture, base };
        queue.subscribe("workers", settings);
        queue
    }

    fn subscribe(&self, name: &str, settings: &Value) {
        let path = format!(
            "{}?api-version={ARM_VERSION}",
            provider_path(&format!(
                "namespaces/contoso/topics/orders/eventSubscriptions/{name}"
            ))
        );
        let body = json!({"properties": {"deliveryConfiguration": {"deliveryMode": "Queue", "queue": settings}}});
        let (status, created) = self.fixture.arm("PUT", &path, &body);
        assert_eq!(status, 201, "{created}");
        let queue = &created["properties"]["deliveryConfiguration"]["queue"];
        for (member, default) in [
            ("receiveLockDurationInSeconds", 60),
            ("maxDeliveryCount", 10),
        ] {
            let expected = settings
                .get(member)
                .cloned()
                .unwrap_or_else(|| json!(default));
            assert_eq!(queue[member], expected, "{created}");
        }
    }

    /// Sends a request with the Event Grid token.
    fn post(&self, operation: &str, query: &str, media: &str, body: &Value) -> Answer {
        let bearer = self.fixture.bearer();
        let path = format!("{}/topics/{operation}?{API}{query}", self.base);
        self.fixture
            .data(&path, media, ("Authorization", &bearer), body)
    }

    fn publish(&self, media: &str, body: &Value) {
        let answer = self.post("orders:publish", "", media, body);
        assert_eq!(
            (answer.status, answer.json()),
            (200, json!({})),
            "{}",
            answer.text()
        );
    }

    /// Receives up to `count` events of `name`, as each one's ID, lock token and delivery count.
    fn receive(&self, name: &str, count: u32) -> Vec<(String, String, u64)> {
        let query = format!("&maxEvents={count}&maxWaitTime=10");
        let answer = self.post(
            &format!("orders/eventsubscriptions/{name}:receive"),
            &query,
            JSON,
            &Value::Null,
        );
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()["value"]
            .as_array()
            .expect("received events")
            .iter()
            .map(|detail| {
                let id = detail["event"]["id"].as_str().expect("an ID");
                assert_eq!(detail["event"], cloud_event(id));
                let properties = &detail["brokerProperties"];
                (
                    id.to_owned(),
                    properties["lockToken"]
                        .as_str()
                        .expect("a lock token")
                        .to_owned(),
                    properties["deliveryCount"].as_u64().expect("a count"),
                )
            })
            .collect()
    }

    /// Receives one event of `workers`, and checks its ID and delivery count.
    fn take(&self, id: &str, count: u64) -> String {
        let mut received = self.receive("workers", 10);
        assert_eq!(received.len(), 1, "{received:?}");
        let (found, token, deliveries) = received.remove(0);
        assert_eq!((found.as_str(), deliveries), (id, count));
        token
    }

    fn settle(&self, action: &str, query: &str, tokens: &[&str]) -> Value {
        let answer = self.post(
            &format!("orders/eventsubscriptions/workers:{action}"),
            query,
            JSON,
            &json!({"lockTokens": tokens}),
        );
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()
    }
}

// covers: event-grid Namespaces_CreateOrUpdate
// covers: event-grid NamespaceTopics_CreateOrUpdate
// covers: event-grid NamespaceTopicEventSubscriptions_CreateOrUpdate
// covers: event-grid PublishCloudEvent
// covers: event-grid PublishCloudEvents
// covers: event-grid ReceiveCloudEvents
// covers: event-grid AcknowledgeCloudEvents
// covers: event-grid ReleaseCloudEvents
// covers: event-grid RejectCloudEvents
#[test]
fn a_namespace_queue_delivers_locks_and_settles_events() {
    let fixture = Fixture::new();
    let queue = Queue::new(&fixture, &json!({}));
    queue.subscribe("audit", &json!({}));

    queue.publish(ONE, &cloud_event("one"));
    let token = queue.take("one", 1);
    assert_eq!(queue.receive("workers", 10), []);
    let released = queue.settle("release", "", &[&token]);
    assert_eq!(
        released,
        json!({"succeededLockTokens": [token], "failedLockTokens": []})
    );
    let token = queue.take("one", 2);
    let rejected = queue.settle("reject", "", &[&token]);
    assert_eq!(
        rejected,
        json!({"succeededLockTokens": [token], "failedLockTokens": []})
    );
    assert_eq!(queue.receive("workers", 10), []);

    queue.publish(
        BATCH,
        &json!([cloud_event("a"), cloud_event("b"), cloud_event("c")]),
    );
    let first = queue.receive("workers", 2);
    let last = queue.receive("workers", 2);
    let received: Vec<_> = first.iter().chain(&last).collect();
    let ids: Vec<&str> = received.iter().map(|event| event.0.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    let tokens: Vec<&str> = received.iter().map(|event| event.1.as_str()).collect();
    let settled = queue.settle(
        "acknowledge",
        "",
        &[tokens[0], "no-such-token", tokens[1], tokens[2]],
    );
    assert_eq!(settled["succeededLockTokens"], json!(tokens));
    assert_eq!(
        settled["failedLockTokens"].as_array().map(Vec::len),
        Some(1)
    );
    let failed = &settled["failedLockTokens"][0];
    assert_eq!(failed["lockToken"], "no-such-token");
    assert_eq!(failed["error"]["code"], "BadToken");
    let renewal = queue.post(
        "orders/eventsubscriptions/workers:renewLock",
        "",
        JSON,
        &json!({"lockTokens": tokens[..1]}),
    );
    assert_refused(&renewal, 501, "NotImplemented");
    assert!(renewal.text().contains("renewLock"), "{}", renewal.text());
    let twice = queue.settle("acknowledge", "", &tokens[..1]);
    assert_eq!(twice["failedLockTokens"][0]["lockToken"], tokens[0]);

    // Each subscription has its own copy of every event.
    let audited: Vec<String> = queue
        .receive("audit", 100)
        .into_iter()
        .map(|event| event.0)
        .collect();
    assert_eq!(audited, ["one", "a", "b", "c"]);
}

#[test]
fn a_lock_a_release_delay_and_a_lifetime_end_on_the_service_clock() {
    let fixture = Fixture::new();
    let queue = Queue::new(
        &fixture,
        &json!({"maxDeliveryCount": 3, "eventTimeToLive": "PT5M"}),
    );
    queue.publish(ONE, &cloud_event("one"));
    let token = queue.take("one", 1);
    fixture.set_clock("2026-12-27T20:00:59Z");
    assert_eq!(queue.receive("workers", 10), []);
    fixture.set_clock("2026-12-27T20:01:00Z");
    let late = queue.settle("acknowledge", "", &[&token]);
    assert_eq!(late["failedLockTokens"][0]["error"]["code"], "BadToken");

    let token = queue.take("one", 2);
    queue.settle("release", "&releaseDelayInSeconds=10", &[&token]);
    fixture.set_clock("2026-12-27T20:01:09Z");
    assert_eq!(queue.receive("workers", 10), []);
    fixture.set_clock("2026-12-27T20:01:10Z");
    let token = queue.take("one", 3);
    // The third delivery was the last that maxDeliveryCount allows.
    queue.settle("release", "", &[&token]);
    assert_eq!(queue.receive("workers", 10), []);

    queue.publish(ONE, &cloud_event("two"));
    fixture.set_clock("2026-12-27T20:06:10Z");
    assert_eq!(queue.receive("workers", 10), []);
}

#[test]
fn a_namespace_refuses_a_bad_caller_address_or_value() {
    let fixture = Fixture::new();
    let queue = Queue::new(&fixture, &json!({}));
    let publish = format!("{}/topics/orders:publish?{API}", queue.base);
    let arm_token = format!("Bearer {}", fixture.arm);
    for auth in [
        ("Authorization", "Bearer x"),
        ("Authorization", arm_token.as_str()),
        ("x-none", ""),
    ] {
        assert_refused(
            &fixture.data(&publish, ONE, auth, &cloud_event("x")),
            401,
            "Unauthorized",
        );
        // A caller without a token can't learn which topics exist.
        let absent = publish.replace("orders", "absent");
        assert_refused(
            &fixture.data(&absent, ONE, auth, &cloud_event("x")),
            401,
            "Unauthorized",
        );
    }
    let bearer = fixture.bearer();
    let old = publish.replace("2024-06-01", "2023-11-01");
    assert_refused(
        &fixture.data(&old, ONE, ("Authorization", &bearer), &cloud_event("x")),
        400,
        "BadRequest",
    );

    let workers = "orders/eventsubscriptions/workers";
    assert_refused(
        &queue.post("absent:publish", "", ONE, &cloud_event("x")),
        404,
        "NotFound",
    );
    let missing = queue.post(
        "orders/eventsubscriptions/absent:receive",
        "",
        JSON,
        &Value::Null,
    );
    assert_refused(&missing, 404, "NotFound");
    assert_refused(
        &queue.post("orders:publish", "", JSON, &cloud_event("x")),
        400,
        "BadRequest",
    );
    let many = Value::Array(vec![cloud_event("x"); 1_001]);
    assert_refused(
        &queue.post("orders:publish", "", BATCH, &many),
        413,
        "PayloadTooLarge",
    );
    for query in [
        "&maxEvents=0",
        "&maxEvents=101",
        "&maxEvents=x",
        "&maxEvents=",
        "&maxWaitTime=9",
        "&maxWaitTime=121",
    ] {
        let answer = queue.post(&format!("{workers}:receive"), query, JSON, &Value::Null);
        assert_refused(&answer, 400, "BadRequest");
    }
    for body in [
        json!({}),
        json!([]),
        json!({"lockTokens": "x"}),
        json!({"lockTokens": [1]}),
        Value::Null,
    ] {
        for action in ["acknowledge", "release", "reject"] {
            assert_refused(
                &queue.post(&format!("{workers}:{action}"), "", JSON, &body),
                400,
                "BadRequest",
            );
        }
    }
    let delay = queue.post(
        &format!("{workers}:release"),
        "&releaseDelayInSeconds=5",
        JSON,
        &json!({"lockTokens": []}),
    );
    assert_refused(&delay, 400, "BadRequest");
    assert_eq!(queue.receive("workers", 10), []);
}
