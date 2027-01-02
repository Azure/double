//! The Resource Manager checks on a consumer group request.

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{CLOCK, Handles, Registry};
use azure_double_provider::resources::{RESOURCES, Resources};
use azure_double_provider::{Bytes, Call, Gate, Origins, Request};

#[test]
fn a_namespace_and_consumer_group_read_or_delete_requires_its_action() {
    let handles = Handles::new()
        .with(&CLOCK, ServiceClock::new())
        .with(&RESOURCES, Resources::default());
    let running = Registry::new(vec![azure_double_event_hubs::declaration()])
        .start(&["event-hubs"], handles)
        .expect("start Event Hubs");
    let provider = &running.providers()[0];
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("namespaceName", "orders".to_owned()),
        ("eventHubName", "updates".to_owned()),
        ("consumerGroupName", "readers".to_owned()),
    ];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    for (route, count, action) in [
        ("event-hubs-namespace-delete", 3, "namespaces/delete"),
        ("event-hubs-namespace-list", 1, "namespaces/read"),
        ("event-hubs-namespace-list-by-group", 2, "namespaces/read"),
        (
            "event-hubs-consumer-group-get",
            5,
            "namespaces/eventhubs/consumergroups/read",
        ),
        (
            "event-hubs-consumer-group-delete",
            5,
            "namespaces/eventhubs/consumergroups/delete",
        ),
    ] {
        let call = Call::new(route, &params[..count], &request, &origins, &gate);
        let access = provider.access(&call).expect(route);
        assert_eq!(access.action, format!("Microsoft.EventHub/{action}"));
    }
}

#[test]
fn writing_a_consumer_group_requires_its_own_action_and_all_captures() {
    let handles = Handles::new()
        .with(&CLOCK, ServiceClock::new())
        .with(&RESOURCES, Resources::default());
    let running = Registry::new(vec![azure_double_event_hubs::declaration()])
        .start(&["event-hubs"], handles)
        .expect("start Event Hubs");
    let provider = &running.providers()[0];
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("namespaceName", "orders".to_owned()),
        ("eventHubName", "updates".to_owned()),
        ("consumerGroupName", "readers".to_owned()),
    ];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let call = Call::new(
        "event-hubs-consumer-group-put",
        &params,
        &request,
        &origins,
        &gate,
    );
    let access = provider.access(&call).expect("a consumer group write");
    assert_eq!(
        access.action,
        "Microsoft.EventHub/namespaces/eventhubs/consumergroups/write"
    );
    let incomplete = call.with_params(&params[..4]);
    assert!(provider.access(&incomplete).is_none());
    assert_eq!(
        provider.handle(&incomplete).status(),
        StatusCode::NOT_IMPLEMENTED
    );
}
