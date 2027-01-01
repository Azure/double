//! The Resource Manager checks on Service Bus routes, and the answer to a route Service Bus
//! doesn't declare.

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::registry::{CLOCK, Handles, RANDOMNESS, Registry, Running};
use azure_double_provider::resources::{RESOURCES, Resources};
use azure_double_provider::serde_json::{self, Value};
use azure_double_provider::{Bytes, Call, Gate, Origins, Request, http::StatusCode};

const NAMESPACES: &str = "Microsoft.ServiceBus/namespaces";

fn start() -> Running {
    let handles = Handles::new()
        .with(&CLOCK, ServiceClock::new())
        .with(&RANDOMNESS, Randomness::from_seed(7))
        .with(&RESOURCES, Resources::default());
    Registry::new(vec![azure_double_service_bus::declaration()])
        .start(&["service-bus"], handles)
        .expect("start Service Bus")
}

#[test]
fn each_route_requires_its_own_action() {
    let running = start();
    let provider = &running.providers()[0];
    // Each route reads only the captures of its own path.
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("namespaceName", "orders".to_owned()),
        ("location", "westus".to_owned()),
        ("operationId", "operation".to_owned()),
        (
            "authorizationRuleName",
            "RootManageSharedAccessKey".to_owned(),
        ),
        ("queueName", "jobs".to_owned()),
        ("topicName", "updates".to_owned()),
        ("subscriptionName", "readers".to_owned()),
        ("ruleName", "%24Default".to_owned()),
    ];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let expected = [
        ("service-bus-namespace-put", "write"),
        ("service-bus-namespace-get", "read"),
        ("service-bus-namespace-delete", "delete"),
        ("service-bus-namespace-list", "read"),
        ("service-bus-namespace-operation-get", "read"),
        ("service-bus-rule-get", "authorizationRules/read"),
        (
            "service-bus-rule-keys",
            "authorizationRules/listkeys/action",
        ),
        ("service-bus-queue-put", "queues/write"),
        ("service-bus-queue-get", "queues/read"),
        ("service-bus-queue-list", "queues/read"),
        ("service-bus-queue-delete", "queues/delete"),
        ("service-bus-topic-put", "topics/write"),
        ("service-bus-topic-get", "topics/read"),
        ("service-bus-topic-list", "topics/read"),
        ("service-bus-topic-delete", "topics/delete"),
        ("service-bus-subscription-put", "topics/subscriptions/write"),
        ("service-bus-subscription-get", "topics/subscriptions/read"),
        ("service-bus-subscription-list", "topics/subscriptions/read"),
        (
            "service-bus-subscription-delete",
            "topics/subscriptions/delete",
        ),
        (
            "service-bus-topic-rule-put",
            "topics/subscriptions/rules/write",
        ),
        (
            "service-bus-topic-rule-get",
            "topics/subscriptions/rules/read",
        ),
        (
            "service-bus-topic-rule-list",
            "topics/subscriptions/rules/read",
        ),
        (
            "service-bus-topic-rule-delete",
            "topics/subscriptions/rules/delete",
        ),
    ];
    let routes: Vec<_> = provider.routes().iter().map(|route| route.id).collect();
    assert_eq!(
        routes,
        expected.map(|(id, _)| id),
        "every route, in the order of its declaration"
    );
    for (id, action) in expected {
        let access = provider
            .access(&Call::new(id, &params, &request, &origins, &gate))
            .unwrap_or_else(|| panic!("checks for {id}"));
        assert_eq!(access.action, format!("{NAMESPACES}/{action}"), "{id}");
    }
}

/// The server passes the provider only route IDs it matched, so a route ID that neither
/// `NamespaceRoute` nor `TopicRoute` declares gets 501 instead of another route's answer.
#[test]
fn an_unknown_route_is_not_implemented() {
    let running = start();
    let provider = &running.providers()[0];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("namespaceName", "orders".to_owned()),
    ];
    let call = Call::new("service-bus-unknown", &params, &request, &origins, &gate);
    let response = provider.handle(&call);
    assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
    let body: Value = serde_json::from_slice(response.body()).expect("JSON");
    assert_eq!(body["error"]["code"], "NotImplemented");
}
