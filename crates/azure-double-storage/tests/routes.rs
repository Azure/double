//! The authorization actions of Table Storage point requests.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{Method, Request, StatusCode};
use azure_double_provider::registry::{CLOCK, Handles, Registry, SHOW_SECRETS};
use azure_double_provider::resources::{RESOURCES, Resources};
use azure_double_provider::{
    Ask, Authorizer, Bytes, Call, Decision, Gate, Origins, Reason, Response,
};

#[derive(Debug)]
struct EchoAction;

impl Authorizer for EchoAction {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        let mut response = Response::new(Bytes::copy_from_slice(ask.action.as_bytes()));
        *response.status_mut() = StatusCode::FORBIDDEN;
        Decision::Deny {
            response,
            reason: Reason::Provider,
        }
    }
}

#[test]
fn reading_and_deleting_the_same_entity_ask_for_different_actions() {
    let handles = Handles::new()
        .with(&CLOCK, ServiceClock::new())
        .with(&RESOURCES, Resources::default())
        .with(&SHOW_SECRETS, false);
    let running = Registry::new(vec![azure_double_storage::declaration()])
        .start(&["storage"], handles)
        .expect("start Storage");
    let gate = Gate::new(Arc::new(EchoAction));
    let origins = Origins::default();
    let entity = "Fruit(PartitionKey='north',RowKey='pear')";
    let params = [
        ("account", "orchard".to_owned()),
        ("entity", entity.to_owned()),
    ];
    for (method, id) in [
        (Method::GET, "table-read-entity"),
        (Method::DELETE, "table-delete-entity"),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(format!("/orchard/{entity}"))
            .header("x-ms-version", "2019-02-02")
            .body(Bytes::new())
            .expect("an entity request");
        let call = Call::new(id, &params, &request, &origins, &gate);
        let response = running.providers()[0].handle(&call);
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.body().as_ref(), id.as_bytes());
    }
}
