use std::sync::atomic::AtomicBool;

use azure_double_provider::resources::{Admission, Scopes};
use azure_double_provider::{Bytes, Gate, Origins, http::Request};

use super::sets::Saved;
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
                let mut other = Saved::clone(&current.value);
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
    let stored = Saved {
        document: Arc::new(json!({"sku":{"capacity":2},"tags":{"phase":"blue"}})),
        admission: Admission::default(),
        power: None,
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
        seed: 0,
        identifiers: AtomicU64::new(0),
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
        seed: 0,
        identifiers: AtomicU64::new(0),
    }
}

/// Sends `route` with the path parameters `params` and the request `uri` and `body` to `compute`.
fn send(
    compute: &Compute,
    (route, params): (&'static str, &[(&'static str, String)]),
    uri: &str,
    body: &str,
) -> Response {
    let (origins, gate) = (Origins::default(), Gate::standard());
    let request = Request::builder()
        .uri(uri)
        .body(Bytes::from(body.to_owned()))
        .expect("a request");
    compute.handle(&Call::new(route, params, &request, &origins, &gate))
}

const SUBSCRIPTION: &str = "sub";
const MACHINE: &str =
    "/subscriptions/sub/resourceGroups/group/providers/Microsoft.Compute/virtualMachines/web";

fn machine(name: &str) -> [(&'static str, String); 3] {
    [
        ("subscriptionId", SUBSCRIPTION.to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("vmName", name.to_owned()),
    ]
}

fn model(tier: &str) -> String {
    json!({
        "location":"eastus","zones":["2"],"tags":{"tier":tier},
        "properties":{"hardwareProfile":{"vmSize":"Standard_D2s_v3"}}
    })
    .to_string()
}

fn put(compute: &Compute, tier: &str) -> StatusCode {
    send(
        compute,
        ("machine-put", &machine("web")),
        "/?api-version=2026-04-01",
        &model(tier),
    )
    .status()
}

fn power_code(compute: &Compute) -> Value {
    let view = send(
        compute,
        ("machine-instance-view", &machine("web")),
        "/?api-version=2026-04-01",
        "",
    );
    assert_eq!(view.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(view.body()).expect("an instance view");
    body["statuses"][1]["code"].clone()
}

#[test]
fn only_the_scale_set_lists_accept_a_continuation() {
    let compute = compute();
    let params = [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("vmScaleSetName", "agents".to_owned()),
    ];
    let list = send(
        &compute,
        ("scale-set-list", &params[..2]),
        "/?continuation=agents",
        "",
    );
    assert_eq!(list.status(), StatusCode::OK);
    let list_all = send(
        &compute,
        ("scale-set-list-all", &params[..1]),
        "/?continuation=agents",
        "",
    );
    assert_eq!(list_all.status(), StatusCode::OK);
    let refused = send(
        &compute,
        ("scale-set-get", &params),
        "/?continuation=agents",
        "",
    );
    assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
    assert!(String::from_utf8_lossy(refused.body()).contains("continuation"));
}

#[test]
fn a_power_action_never_reaches_a_machine_recreated_under_it() {
    let compute = compute();
    assert_eq!(put(&compute, "web"), StatusCode::CREATED);
    let stale = compute
        .sets
        .get(&compute.resources, MACHINE)
        .expect("the first machine");

    let deleted = send(
        &compute,
        ("machine-delete", &machine("web")),
        "/?api-version=2026-04-01",
        "",
    );
    assert_eq!(deleted.status(), StatusCode::ACCEPTED);
    assert_eq!(put(&compute, "web"), StatusCode::CREATED);
    assert!(matches!(
        compute.transition(MACHINE, &stale, machines::Action::PowerOff),
        Ok(false)
    ));
    assert_eq!(power_code(&compute), "PowerState/running");

    let current = compute
        .sets
        .get(&compute.resources, MACHINE)
        .expect("the second machine");
    assert!(matches!(
        compute.transition(MACHINE, &current, machines::Action::PowerOff),
        Ok(true)
    ));
    assert_eq!(put(&compute, "api"), StatusCode::OK);
    assert!(matches!(
        compute.transition(MACHINE, &current, machines::Action::Start),
        Ok(false)
    ));
    assert_eq!(power_code(&compute), "PowerState/stopped");
}

#[test]
fn an_operation_link_resolves_only_on_its_route_and_location() {
    let compute = compute();
    assert_eq!(put(&compute, "web"), StatusCode::CREATED);
    let accepted = send(
        &compute,
        ("machine-power-off", &machine("web")),
        "/?api-version=2026-04-01",
        "",
    );
    assert_eq!(accepted.status(), StatusCode::ACCEPTED);
    let link = accepted.headers()["azure-asyncoperation"]
        .to_str()
        .expect("a link")
        .to_owned();
    let (path, query) = link.split_once('?').expect("a query");
    let number = path.rsplit('/').next().expect("an operation ID").to_owned();
    assert_eq!(
        path,
        format!(
            "/subscriptions/sub/providers/Microsoft.Compute/locations/eastus/operations/{number}"
        )
    );
    let status = |location: &str| {
        let params = [
            ("subscriptionId", SUBSCRIPTION.to_owned()),
            ("location", location.to_owned()),
            ("operationId", number.clone()),
        ];
        send(
            &compute,
            ("compute-operation-status", &params),
            &format!("/?{query}"),
            "",
        )
        .status()
    };
    assert_eq!(status("eastus"), StatusCode::OK);
    assert_eq!(status("EastUS"), StatusCode::OK);
    assert_eq!(status("westus"), StatusCode::NOT_IMPLEMENTED);
    let result = [
        ("subscriptionId", SUBSCRIPTION.to_owned()),
        ("operationId", number),
    ];
    assert_eq!(
        send(&compute, ("scale-set-result", &result), "/", "").status(),
        StatusCode::NOT_IMPLEMENTED
    );

    let version = "1";
    let _ = compute.operations.put(
        &operation_path(SUBSCRIPTION, version).to_ascii_lowercase(),
        (),
        Precondition::None,
    );
    let scale_set = [
        ("subscriptionId", SUBSCRIPTION.to_owned()),
        ("location", "eastus".to_owned()),
        ("operationId", version.to_owned()),
    ];
    assert_eq!(
        send(&compute, ("compute-operation-status", &scale_set), "/", "").status(),
        StatusCode::NOT_IMPLEMENTED
    );
}

#[test]
fn a_missing_machine_is_recorded_only_for_get() {
    let compute = compute();
    let absent = machine("absent");
    let get = send(&compute, ("machine-get", &absent), "/", "");
    assert_eq!(get.status(), StatusCode::NOT_FOUND);
    for route in [
        "machine-instance-view",
        "machine-power-off",
        "machine-start",
        "machine-deallocate",
    ] {
        let refused = send(&compute, (route, &absent), "/", "");
        assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED, "{route}");
    }
}

#[test]
fn the_subscription_scale_set_list_leaves_out_virtual_machines() {
    let compute = compute();
    assert_eq!(put(&compute, "web"), StatusCode::CREATED);

    let list = send(
        &compute,
        ("scale-set-list-all", &machine("web")[..1]),
        "/?api-version=2026-04-01",
        "",
    );

    assert_eq!(list.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(list.body()).expect("a scale set page");
    assert_eq!(body["value"], json!([]));
}
