//! Scale sets through the Resource Manager gateway and the instance's own authority.

use crate::support::graph::{CLIENT, Graph};
use crate::support::instance::{Answer, send};
use serde_json::{Value, json};

const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";

/// An instance with one subscription and a Resource Manager bearer credential for it.
fn start() -> (Graph, String) {
    let graph = Graph::start(|document| {
        document["subscriptions"] = json!([{"subscriptionId":SUBSCRIPTION,"displayName":"Test"}]);
        document["servicePrincipals"].as_array_mut().expect("principals").push(json!({
            "id":"bbbbbbbb-0000-4000-8000-000000000001",
            "appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013",
            "servicePrincipalNames":["https://management.azure.com","https://management.azure.com/"]
        }));
    });
    graph.stop_clock_at("2030-01-02T03:04:05Z");
    let token = graph.app_token(CLIENT, &graph.secret, "https://management.azure.com");
    (graph, format!("Bearer {token}"))
}

fn send_as(
    graph: &Graph,
    bearer: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Answer {
    let mut all = vec![
        ("Authorization", bearer),
        ("Content-Type", "application/json"),
    ];
    all.extend_from_slice(headers);
    send(
        graph.instance.port("resourceManager"),
        method,
        path,
        &all,
        body.as_bytes(),
    )
}

/// A Uniform model whose network interface references a subnet in `group`.
fn uniform(group: &str) -> Value {
    json!({
        "location":"westus", "sku":{"name":"Standard_DS1_v2","capacity":3},
        "tags":{"old":"remove"},
        "properties":{"orchestrationMode":"Uniform","upgradePolicy":{"mode":"Manual"},
            "virtualMachineProfile":{
                "storageProfile":{"imageReference":{"id":"/images/sample"}},
                "osProfile":{"adminUsername":"dev","linuxConfiguration":{"ssh":{"publicKeys":[{
                    "path":"/home/dev/.ssh/authorized_keys","keyData":crate::support::authority::random()
                }]}}},
                "networkProfile":{"networkInterfaceConfigurations":[{"name":"primary","properties":{
                    "primary":true,"ipConfigurations":[{"name":"internal","properties":{
                        "subnet":{"id":format!("{group}/providers/Microsoft.Network/virtualNetworks/test/subnets/build")}
                    }}]
                }}]}
            }}
    })
}

// covers: compute VirtualMachineScaleSets_CreateOrUpdate
// covers: compute VirtualMachineScaleSets_Get
// covers: compute VirtualMachineScaleSets_List
// covers: compute VirtualMachineScaleSets_Delete
#[test]
fn scale_sets_share_group_scope_and_follow_local_operation_links() {
    let (graph, bearer) = start();
    let request =
        |method: &str, path: &str, body: &str| send_as(&graph, &bearer, method, path, &[], body);
    let group = format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/Builders");
    let created = request(
        "PUT",
        &format!("{group}?api-version=2024-11-01"),
        r#"{"location":"westus"}"#,
    );
    assert_eq!(created.status, 201, "{}", created.text());
    let collection = format!("{group}/providers/Microsoft.Compute/virtualMachineScaleSets");
    let list = format!("{collection}?api-version=2026-03-01");
    let item = format!("{collection}/Agents?api-version=2026-03-01");
    let origin = graph
        .instance
        .endpoint("resourceManager")
        .trim_end_matches('/');
    let poll = |link: &str| request("GET", link.strip_prefix(origin).expect("local link"), "");
    let mut model = uniform(&group);
    let put = request("PUT", &item, &model.to_string());
    assert_eq!(put.status, 201, "{}", put.text());
    let result = poll(put.header("location").expect("create location"));
    assert_eq!(result.status, 200);
    assert_eq!(
        result.json()["properties"]["provisioningState"],
        "Succeeded"
    );
    model["tags"] = json!({"new":"keep"});
    assert_eq!(request("PUT", &item, &model.to_string()).status, 200);
    let read = request("GET", &item.to_ascii_lowercase(), "");
    assert_eq!(read.status, 200);
    assert_eq!(read.json()["tags"], model["tags"]);
    assert_eq!(read.json()["sku"]["capacity"], 3);
    assert_eq!(
        request("GET", &list, "").json()["value"],
        json!([read.json()])
    );
    let mut extended = model.clone();
    extended["properties"]["virtualMachineProfile"]["extensionProfile"] =
        json!({"extensions":[{"name":"setup","properties":{"type":"CustomScript"}}]});
    let group_delete = format!("{group}?api-version=2024-11-01");
    refuses_extensions_and_group_delete(
        &request,
        &format!("{collection}/Extended?api-version=2026-03-01"),
        &extended,
        &group_delete,
    );
    assert_eq!(
        request("GET", &list, "").json()["value"],
        json!([read.json()])
    );
    assert_eq!(request("GET", &item, "").status, 200);
    let deleted = request("DELETE", &item, "");
    assert_eq!(deleted.status, 202);
    assert_eq!(
        poll(deleted.header("location").expect("delete location")).status,
        204
    );
    assert_eq!(
        request("GET", &list, "").json()["value"],
        Value::Array(vec![])
    );
    assert_eq!(request("DELETE", &item, "").status, 204);
    assert_eq!(request("DELETE", &group_delete, "").status, 202);
}

// covers: compute VirtualMachineScaleSets_ListAll
#[test]
fn the_subscription_list_pages_over_every_group_and_omits_deleted_sets() {
    let (graph, bearer) = start();
    let request =
        |method: &str, path: &str, body: &str| send_as(&graph, &bearer, method, path, &[], body);
    let origin = graph
        .instance
        .endpoint("resourceManager")
        .trim_end_matches('/');
    let mut ids = Vec::new();
    for (group, name) in [
        ("Builders", "Agents"),
        ("Builders", "spare"),
        ("testers", "agents"),
    ] {
        let group = format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}");
        let created = request(
            "PUT",
            &format!("{group}?api-version=2024-11-01"),
            r#"{"location":"westus"}"#,
        );
        assert!(matches!(created.status, 200 | 201), "{}", created.text());
        let id = format!("{group}/providers/Microsoft.Compute/virtualMachineScaleSets/{name}");
        let put = request(
            "PUT",
            &format!("{id}?api-version=2026-03-01"),
            &uniform(&group).to_string(),
        );
        assert_eq!(put.status, 201, "{}", put.text());
        ids.push(id);
    }
    let list_all = || {
        let mut next = format!(
            "{origin}/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Compute/virtualMachineScaleSets?api-version=2026-03-01"
        );
        let mut found = Vec::new();
        loop {
            let page = request("GET", next.strip_prefix(origin).expect("local link"), "");
            assert_eq!(page.status, 200, "{}", page.text());
            let page = page.json();
            let items = page["value"].as_array().expect("value");
            assert!(items.len() <= 1);
            found.extend(
                items
                    .iter()
                    .map(|item| item["id"].as_str().expect("id").to_owned()),
            );
            assert!(found.len() <= 3, "the pages repeat: {found:?}");
            match page["nextLink"].as_str() {
                Some(link) => link.clone_into(&mut next),
                None => return found,
            }
        }
    };
    assert_eq!(list_all(), ids);
    let testers = format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/testers");
    assert_eq!(
        request("DELETE", &format!("{}?api-version=2026-03-01", ids[2]), "").status,
        202
    );
    let deleted = request("DELETE", &format!("{testers}?api-version=2024-11-01"), "");
    assert_eq!(deleted.status, 202, "{}", deleted.text());
    assert_eq!(list_all(), ids[..2]);
}

// covers: compute VirtualMachineScaleSets_Update
#[test]
fn a_patch_merges_the_sku_and_replaces_tags_and_refuses_the_rest() {
    let (graph, bearer) = start();
    let request =
        |method: &str, path: &str, body: &str| send_as(&graph, &bearer, method, path, &[], body);
    let group = format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/Builders");
    let created = request(
        "PUT",
        &format!("{group}?api-version=2024-11-01"),
        r#"{"location":"westus"}"#,
    );
    assert_eq!(created.status, 201, "{}", created.text());
    let collection = format!("{group}/providers/Microsoft.Compute/virtualMachineScaleSets");
    let item = format!("{collection}/Agents?api-version=2026-03-01");
    let put = request("PUT", &item, &uniform(&group).to_string());
    assert_eq!(put.status, 201, "{}", put.text());
    let mut expected = request("GET", &item, "").json();

    let patched = request(
        "PATCH",
        &item.to_ascii_lowercase(),
        r#"{"tags":{"phase":"green"},"sku":{"capacity":5}}"#,
    );
    assert_eq!(patched.status, 200, "{}", patched.text());
    expected["tags"] = json!({"phase":"green"});
    expected["sku"]["capacity"] = json!(5);
    assert_eq!(patched.json(), expected);
    assert_eq!(request("GET", &item, "").json(), expected);

    let renamed = request("PATCH", &item, r#"{"sku":{"name":"Standard_DS2_v2"}}"#);
    assert_eq!(renamed.status, 200, "{}", renamed.text());
    expected["sku"]["name"] = json!("Standard_DS2_v2");
    assert_eq!(request("GET", &item, "").json(), expected);

    // Each body changes the capacity too, so a refusal that saves first shows up in the GET.
    for (body, field) in [
        (
            r#"{"sku":{"capacity":9},"properties":{"upgradePolicy":{"mode":"Automatic"}}}"#,
            "properties.upgradePolicy",
        ),
        (r#"{"sku":{"capacity":9},"zones":["1"]}"#, "zones"),
        (r#"{"sku":{"capacity":9,"tier":"Standard"}}"#, "sku.tier"),
        (r#"{"sku":{"capacity":9},"tags":{"phase":1}}"#, "tags"),
        (r#"{"sku":{"capacity":-1}}"#, "sku.capacity"),
    ] {
        let refused = request("PATCH", &item, body);
        assert_not_implemented(&refused, field);
        assert_eq!(request("GET", &item, "").json(), expected, "{body}");
    }
    for header in ["If-Match", "If-None-Match"] {
        let refused = send_as(
            &graph,
            &bearer,
            "PATCH",
            &item,
            &[(header, "*")],
            r#"{"sku":{"capacity":9}}"#,
        );
        assert_not_implemented(&refused, header);
        assert_eq!(request("GET", &item, "").json(), expected, "{header}");
    }
    let absent = format!("{collection}/absent?api-version=2026-03-01");
    let missing = request("PATCH", &absent, r#"{"sku":{"capacity":9}}"#);
    assert_not_implemented(&missing, "existing scale sets");
    assert_eq!(request("GET", &absent, "").status, 501);
}

#[test]
fn a_patch_refuses_a_capacity_above_the_signed_64_bit_limit() {
    assert_patch_refused(
        r#"{"sku":{"capacity":9223372036854775808}}"#,
        "sku.capacity",
    );
}

#[test]
fn a_patch_refuses_an_empty_properties_object() {
    assert_patch_refused(r#"{"properties":{},"sku":{"capacity":9}}"#, "'properties'");
}

/// Patches a new scale set with `body`, and checks the refusal names `named` and saves nothing.
fn assert_patch_refused(body: &str, named: &str) {
    let (graph, bearer) = start();
    let request =
        |method: &str, path: &str, body: &str| send_as(&graph, &bearer, method, path, &[], body);
    let group = format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/builders");
    let created = request(
        "PUT",
        &format!("{group}?api-version=2024-11-01"),
        r#"{"location":"westus"}"#,
    );
    assert_eq!(created.status, 201, "{}", created.text());
    let item = format!(
        "{group}/providers/Microsoft.Compute/virtualMachineScaleSets/agents?api-version=2026-03-01"
    );
    let put = request("PUT", &item, &uniform(&group).to_string());
    assert_eq!(put.status, 201, "{}", put.text());
    let stored = request("GET", &item, "").json();

    assert_not_implemented(&request("PATCH", &item, body), named);
    assert_eq!(request("GET", &item, "").json(), stored);
}

fn assert_not_implemented(refused: &Answer, named: &str) {
    assert_eq!(refused.status, 501, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "NotImplemented");
    assert!(
        refused.json()["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains(named)),
        "{}",
        refused.text()
    );
}

/// A PUT with `extensionProfile` is refused before it saves anything, and the group that still
/// holds a scale set refuses its delete.
fn refuses_extensions_and_group_delete(
    request: &dyn Fn(&str, &str, &str) -> Answer,
    extended_item: &str,
    extended: &Value,
    group_delete: &str,
) {
    let refused = request("PUT", extended_item, &extended.to_string());
    assert_eq!(refused.status, 501, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "NotImplemented");
    assert!(
        refused.json()["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("extensionProfile")),
        "{}",
        refused.text()
    );
    let held = request("DELETE", group_delete, "");
    assert_eq!(held.status, 501, "{}", held.text());
}
