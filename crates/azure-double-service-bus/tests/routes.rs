//! The Resource Manager checks on Service Bus rules.

use azure_double_ambient::ServiceClock;
use azure_double_provider::registry::{CLOCK, Handles, Registry};
use azure_double_provider::resources::{RESOURCES, Resources};
use azure_double_provider::{Bytes, Call, Gate, Origins, Request};

#[test]
fn a_subscription_rule_and_a_namespace_rule_require_different_captures_and_actions() {
    let handles = Handles::new()
        .with(&CLOCK, ServiceClock::new())
        .with(&RESOURCES, Resources::default());
    let running = Registry::new(vec![azure_double_service_bus::declaration()])
        .start(&["service-bus"], handles)
        .expect("start Service Bus");
    let provider = &running.providers()[0];
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("namespaceName", "orders".to_owned()),
        ("topicName", "updates".to_owned()),
        ("subscriptionName", "readers".to_owned()),
        ("ruleName", "%24Default".to_owned()),
    ];
    let request = Request::new(Bytes::new());
    let (origins, gate) = (Origins::new(Vec::new()), Gate::standard());
    let access = |id, params: &[(&'static str, String)]| {
        provider.access(&Call::new(id, params, &request, &origins, &gate))
    };
    let rule = access("service-bus-topic-rule-get", &params).expect("a subscription rule");
    assert_eq!(
        rule.action,
        "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules/read"
    );
    assert!(access("service-bus-rule-get", &params).is_none());
    let mut namespace = params[..3].to_vec();
    namespace.push((
        "authorizationRuleName",
        "RootManageSharedAccessKey".to_owned(),
    ));
    let rule = access("service-bus-rule-get", &namespace).expect("a namespace rule");
    assert_eq!(
        rule.action,
        "Microsoft.ServiceBus/namespaces/authorizationRules/read"
    );
    assert!(access("service-bus-topic-rule-get", &namespace).is_none());
}
