//! Two changes that add the same subscription to two tenants at the same moment, under thread
//! schedules that `shuttle` explores. A subscription belongs to one tenant, so in every schedule
//! exactly one change succeeds, the other is refused with the tenant that won, and the directory
//! holds the subscription once.
//!
//! Each test runs a series of random schedules and a series of PCT schedules from a fixed seed.
//! A failure prints the schedule that failed.

use std::sync::Arc;

use azure_double_directory::{Collection, Directory, Resource, Tenant};
use azure_double_provider::ManagementError;
use serde_json::{Map, Value, json};
use shuttle::scheduler::PctScheduler;
use shuttle::{Config, Runner, thread};

const ITERATIONS: usize = 500;
const PCT_DEPTH: usize = 3;
const SEED: u64 = 0x5EED_5B5C;

const FIRST: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const SECOND: &str = "784a16c7-f35a-4302-aea4-6f8c3619f42c";
const SUBSCRIPTION: &str = "3f2b8c1e-5a47-4d0b-9c6e-2a8f71d4e905";

fn tenant(id: &str, subscriptions: &Value) -> Map<String, Value> {
    let document = json!({ "organization": { "id": id }, "subscriptions": subscriptions });
    document.as_object().expect("an object").clone()
}

fn holders(directory: &Directory) -> Vec<String> {
    directory
        .tenants()
        .iter()
        .filter(|tenant| {
            tenant
                .resource(Collection::Subscriptions, SUBSCRIPTION)
                .is_some()
        })
        .map(|tenant| tenant.id().to_owned())
        .collect()
}

/// Runs `first` and `second` on two threads, then checks that exactly one added the
/// subscription and the other was refused with the winner's tenant id.
fn race(
    setup: fn(&Directory),
    first: fn(&Directory) -> Result<(), ManagementError>,
    second: fn(&Directory) -> Result<(), ManagementError>,
) {
    let directory = Arc::new(Directory::with_yield_point(thread::yield_now));
    setup(&directory);
    let threads = [first, second].map(|change| {
        let directory = Arc::clone(&directory);
        thread::spawn(move || change(&directory))
    });
    let [first, second] = threads.map(|thread| thread.join().expect("a change panicked"));
    let holders = holders(&directory);
    assert_eq!(
        holders.len(),
        1,
        "tenants with the subscription: {holders:?}"
    );
    let refused = match (first, second) {
        (Ok(()), Err(refused)) | (Err(refused), Ok(())) => refused,
        (first, second) => panic!("expected one change to win: {first:?}, {second:?}"),
    };
    assert_eq!(refused.code, "InvalidInput");
    assert!(
        refused.message.contains(&format!(
            "is {SUBSCRIPTION}, which tenant {} already has.",
            holders[0]
        )),
        "{}",
        refused.message
    );
    let winner = directory
        .tenant(&holders[0])
        .expect("the winning tenant is in the directory");
    let found = winner
        .resource(Collection::Subscriptions, SUBSCRIPTION)
        .expect("the subscription is in the winning tenant");
    assert_eq!(found.graph()["tenantId"], holders[0].as_str());
}

fn check(
    setup: fn(&Directory),
    first: fn(&Directory) -> Result<(), ManagementError>,
    second: fn(&Directory) -> Result<(), ManagementError>,
) {
    shuttle::check_random_with_seed(move || race(setup, first, second), SEED, ITERATIONS);
    let pct = PctScheduler::new_from_seed(SEED, PCT_DEPTH, ITERATIONS);
    Runner::new(pct, Config::new()).run(move || race(setup, first, second));
}

fn import(directory: &Directory, id: &str) -> Result<Arc<Tenant>, ManagementError> {
    directory.import(
        &tenant(id, &json!([{ "subscriptionId": SUBSCRIPTION }])),
        None,
    )
}

fn set(directory: &Directory, id: &str) -> Result<Resource, ManagementError> {
    directory.set_resource(
        id,
        Collection::Subscriptions,
        SUBSCRIPTION,
        &Map::new(),
        None,
    )
}

/// Two imports that create two tenants with the same subscription.
#[test]
fn two_imports_never_both_add_one_subscription() {
    check(
        |_| {},
        |directory| import(directory, FIRST).map(|_| ()),
        |directory| import(directory, SECOND).map(|_| ()),
    );
}

/// The management API's write of one subscription, racing an import into another tenant.
#[test]
fn a_set_and_an_import_never_both_add_one_subscription() {
    check(
        |directory| {
            directory
                .import(&tenant(SECOND, &json!([])), None)
                .expect("the second tenant imports");
        },
        |directory| import(directory, FIRST).map(|_| ()),
        |directory| set(directory, SECOND).map(|_| ()),
    );
}
