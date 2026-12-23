//! Which resource groups the search reads: `Groups::existing`.

use super::{SUB, TENANT, group_at, stopped, westus};
use crate::resource_groups::{DELETE_DELAY, Groups};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::resources::Resources;
use serde_json::{Value, json};

/// The groups that exist are the ones `ResourceGroups_Get` reads: a group whose delete is in
/// progress is in, and it is gone once the service clock reaches the delete's end. A group
/// whose subscription the holder doesn't answer for is never in.
#[test]
fn the_existing_groups_are_the_ones_a_read_finds_in_a_held_subscription() {
    let groups = Groups::with_seed(7);
    let (clock, start) = stopped();
    let held = |subscription: &str| (subscription == SUB).then_some(TENANT);
    let existing = |held: &dyn Fn(&str) -> Option<&'static str>| {
        groups
            .existing(&clock.progress(), &Resources::default(), held)
            .into_iter()
            .map(|(tenant, group)| (tenant, group["name"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        group_at(&groups, &clock, Method::PUT, &westus()).status(),
        StatusCode::CREATED
    );
    assert_eq!(existing(&held), [(TENANT, json!("g"))]);
    assert_eq!(existing(&|_| None), Vec::<(&str, Value)>::new());

    let deleted = group_at(&groups, &clock, Method::DELETE, &Value::Null);
    assert_eq!(deleted.status(), StatusCode::ACCEPTED);
    assert_eq!(existing(&held), [(TENANT, json!("g"))]);

    clock
        .set(start + DELETE_DELAY, None)
        .expect("the clock is set");
    assert_eq!(existing(&held), Vec::<(&str, Value)>::new());
}
