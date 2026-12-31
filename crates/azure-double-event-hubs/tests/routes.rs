//! The Resource Manager checks on a consumer group request.

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{CLOCK, Handles, RANDOMNESS, Registry};
use azure_double_provider::resources::{RESOURCES, Resources};
use azure_double_provider::{Bytes, Call, Gate, Origins, Request};

#[test]
fn writing_a_consumer_group_requires_its_own_action_and_all_captures() {
    let handles = Handles::new()
        .with(&CLOCK, ServiceClock::new())
        .with(&RANDOMNESS, Randomness::from_seed(7))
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
