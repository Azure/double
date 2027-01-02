use azure_double_provider::{Bytes, Gate, Origins, http::Request};

use super::*;

#[test]
fn only_the_scale_set_lists_accept_a_continuation() {
    let compute = Compute {
        resources: Resources::default(),
        sets: Arc::new(Sets::default()),
        deletions: Store::new(),
    };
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
