//! Scale sets through the Resource Manager gateway and the instance's own authority.

use crate::support::graph::{CLIENT, Graph};
use crate::support::instance::{Answer, send};
use serde_json::{Value, json};

/// An instance whose tenant owns `subscription` and has Resource Manager's service principal.
fn with_subscription(subscription: &str) -> Graph {
    Graph::start(|document| {
        document["subscriptions"] = json!([{"subscriptionId":subscription,"displayName":"Test"}]);
        document["servicePrincipals"].as_array_mut().expect("principals").push(json!({
            "id":"bbbbbbbb-0000-4000-8000-000000000001",
            "appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013",
            "servicePrincipalNames":["https://management.azure.com","https://management.azure.com/"]
        }));
    })
}

/// The resource inventory counts one scale set and lists it by `id` and its type.
fn assert_inventory_holds(graph: &Graph, id: &str) {
    let kind = "Microsoft.Compute/virtualMachineScaleSets";
    assert_eq!(
        graph.instance.inventory("compute", kind),
        (1, vec![(id.to_owned(), kind.to_owned())]),
        "the inventory counts and lists the scale set"
    );
}

// covers: compute VirtualMachineScaleSets_CreateOrUpdate
// covers: compute VirtualMachineScaleSets_Get
// covers: compute VirtualMachineScaleSets_List
// covers: compute VirtualMachineScaleSets_Delete
#[test]
fn scale_sets_share_group_scope_and_follow_local_operation_links() {
    let subscription = "aaaaaaaa-0000-4000-8000-000000000001";
    let graph = with_subscription(subscription);
    graph.stop_clock_at("2030-01-02T03:04:05Z");
    let token = graph.app_token(CLIENT, &graph.secret, "https://management.azure.com");
    let bearer = format!("Bearer {token}");
    let request = |method: &str, path: &str, body: &str| {
        send(
            graph.instance.port("resourceManager"),
            method,
            path,
            &[
                ("Authorization", &bearer),
                ("Content-Type", "application/json"),
            ],
            body.as_bytes(),
        )
    };
    let group = format!("/subscriptions/{subscription}/resourceGroups/Builders");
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
    let mut model = json!({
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
    });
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
    assert_inventory_holds(&graph, &format!("{collection}/Agents"));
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
