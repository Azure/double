use std::sync::atomic::{AtomicBool, Ordering};

use azure_double_provider::resources::{Admission, Scopes};
use azure_double_provider::{Bytes, Gate, Origins, http::Request};

use super::sets::ScaleSet;
use super::*;

const ID: &str = "/subscriptions/sub/resourcegroups/group/providers/microsoft.compute/virtualmachinescalesets/agents";

/// Changes the stored set once, after an update has read it and before the update writes it.
struct Race {
    sets: Arc<Sets>,
    delete: bool,
    raced: AtomicBool,
}

impl Scopes for Race {
    fn refuse_write(&self, _: &str, _: &Resources) -> Option<Response> {
        None
    }

    fn enter(&self, _: &str, _: &Resources) -> Result<Option<u64>, Response> {
        if !self.raced.swap(true, Ordering::Relaxed) {
            let current = self.sets.0.get(ID).expect("the stored set");
            if self.delete {
                let _ = self.sets.0.delete(ID, Precondition::None);
            } else {
                let mut other = ScaleSet::clone(&current.value);
                let mut document = Value::clone(&other.document);
                document["sku"]["capacity"] = json!(7);
                other.document = Arc::new(document);
                let _ = self.sets.0.put(ID, other, Precondition::None);
            }
        }
        Ok(None)
    }
}

/// Patches a tag while another request changes the set, and returns the status and the stored set.
fn patch_during(delete: bool) -> (StatusCode, Option<Value>) {
    let (resources, sets) = (Resources::default(), Arc::new(Sets::default()));
    let stored = ScaleSet {
        document: Arc::new(json!({"sku":{"capacity":2},"tags":{"phase":"blue"}})),
        admission: Admission::default(),
        power: Power::default(),
    };
    let _ = sets.0.put(ID, stored, Precondition::None);
    let race = Race {
        sets: Arc::clone(&sets),
        delete,
        raced: AtomicBool::new(false),
    };
    resources.govern("race", Arc::new(race));
    let compute = Compute {
        resources,
        sets: Arc::clone(&sets),
        operations: Store::new(),
    };
    let (origins, gate) = (Origins::default(), Gate::standard());
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("vmScaleSetName", "agents".to_owned()),
    ];
    let request = Request::builder()
        .body(Bytes::from_static(br#"{"tags":{"phase":"green"}}"#))
        .expect("a tag update");
    let call = Call::new("scale-set-patch", &params, &request, &origins, &gate);

    let status = compute.handle(&call).status();

    let stored = sets
        .0
        .get(ID)
        .map(|entry| Value::clone(&entry.value.document));
    (status, stored)
}

#[test]
fn a_patch_keeps_a_concurrent_write() {
    let (status, stored) = patch_during(false);

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        stored,
        Some(json!({"sku":{"capacity":7},"tags":{"phase":"green"}}))
    );
}

#[test]
fn a_patch_does_not_bring_back_a_concurrently_deleted_set() {
    let (status, stored) = patch_during(true);

    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(stored, None);
}

fn compute() -> Compute {
    Compute {
        resources: Resources::default(),
        sets: Arc::new(Sets::default()),
        operations: Store::new(),
    }
}

// No response reports the recorded power state until the set has VM instances.
#[test]
fn power_actions_record_a_state_that_writes_keep_and_a_new_set_resets() {
    let compute = compute();
    let (origins, gate) = (Origins::default(), Gate::standard());
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("vmScaleSetName", "agents".to_owned()),
    ];
    let id = format!("{}/agents", collection("sub", "group"));
    let write = |tags| {
        let model = json!({"tags":tags});
        let written = compute
            .sets
            .write(&compute.resources, &id, &model, None, Precondition::None);
        written.expect("a write");
    };
    let power = || {
        compute
            .sets
            .get(&compute.resources, &id)
            .map(|entry| entry.value.power)
    };
    let act = |route| {
        let request = Request::new(Bytes::new());
        let call = Call::new(route, &params, &request, &origins, &gate);
        assert_eq!(compute.handle(&call).status(), StatusCode::ACCEPTED);
    };

    write("first");
    assert_eq!(power(), Some(Power::Running));
    for (route, state) in [
        ("scale-set-power-off", Power::Stopped),
        ("scale-set-restart", Power::Stopped),
        ("scale-set-start", Power::Running),
        ("scale-set-deallocate", Power::Deallocated),
    ] {
        act(route);
        assert_eq!(power(), Some(state), "{route}");
    }
    write("replaced");
    assert_eq!(power(), Some(Power::Deallocated));
    compute
        .sets
        .0
        .delete(&id.to_ascii_lowercase(), Precondition::None)
        .expect("a delete");
    write("again");
    assert_eq!(power(), Some(Power::Running));
}

#[test]
fn each_power_and_instance_view_route_requires_its_own_action() {
    let compute = compute();
    let (origins, gate) = (Origins::default(), Gate::standard());
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("vmScaleSetName", "agents".to_owned()),
    ];
    let request = Request::new(Bytes::new());

    for (route, action) in [
        ("scale-set-start", "start/action"),
        ("scale-set-power-off", "powerOff/action"),
        ("scale-set-deallocate", "deallocate/action"),
        ("scale-set-restart", "restart/action"),
        ("scale-set-instance-view", "instanceView/read"),
    ] {
        let call = Call::new(route, &params, &request, &origins, &gate);
        let access = compute.access(&call).expect("checks for the route");
        assert_eq!(access.action, format!("{TYPE}/{action}"), "{route}");
    }
}

#[test]
fn only_the_scale_set_lists_accept_a_continuation() {
    let compute = compute();
    let (origins, gate) = (Origins::default(), Gate::standard());
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("vmScaleSetName", "agents".to_owned()),
    ];
    let request = Request::builder()
        .uri("/?continuation=agents")
        .body(Bytes::new())
        .expect("a continuation query");
    let list = Call::new("scale-set-list", &params[..2], &request, &origins, &gate);
    let get = Call::new("scale-set-get", &params, &request, &origins, &gate);

    let list_all = Call::new(
        "scale-set-list-all",
        &params[..1],
        &request,
        &origins,
        &gate,
    );

    assert_eq!(compute.handle(&list).status(), StatusCode::OK);
    assert_eq!(compute.handle(&list_all).status(), StatusCode::OK);
    let refused = compute.handle(&get);
    assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
    assert!(String::from_utf8_lossy(refused.body()).contains("continuation"));
}
