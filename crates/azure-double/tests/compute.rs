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

// covers: compute VirtualMachines_CreateOrUpdate
// covers: compute VirtualMachines_Get
// covers: compute VirtualMachines_List
// covers: compute VirtualMachines_Delete
// covers: compute VirtualMachines_InstanceView
// covers: compute VirtualMachines_PowerOff
// covers: compute VirtualMachines_Start
// covers: compute VirtualMachines_Deallocate
#[test]
fn virtual_machines_change_power_state_through_local_operations() {
    let subscription = "aaaaaaaa-0000-4000-8000-000000000002";
    let graph = Graph::start(|document| {
        document["subscriptions"] = json!([{"subscriptionId":subscription,"displayName":"Test"}]);
        document["servicePrincipals"].as_array_mut().expect("principals").push(json!({
            "id":"bbbbbbbb-0000-4000-8000-000000000002",
            "appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013",
            "servicePrincipalNames":["https://management.azure.com","https://management.azure.com/"]
        }));
    });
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
    let origin = graph
        .instance
        .endpoint("resourceManager")
        .trim_end_matches('/')
        .to_owned();
    let poll = |answer: &Answer, header: &str| {
        let link = answer.header(header).expect("operation link").to_owned();
        request("GET", link.strip_prefix(&origin).expect("local link"), "")
    };
    let group = format!("/subscriptions/{subscription}/resourceGroups/Fleet");
    let created = request(
        "PUT",
        &format!("{group}?api-version=2024-11-01"),
        r#"{"location":"westus"}"#,
    );
    assert_eq!(created.status, 201, "{}", created.text());
    let collection = format!("{group}/providers/Microsoft.Compute/virtualMachines");
    let list = format!("{collection}?api-version=2026-04-01");
    let vm =
        |suffix: &str, version: &str| format!("{collection}/web{suffix}?api-version={version}");
    let item = vm("", "2026-04-01");

    let absent = request("GET", &item, "");
    assert_eq!(absent.status, 404, "{}", absent.text());
    assert_eq!(absent.json()["error"]["code"], "ResourceNotFound");
    assert_eq!(
        request("POST", &vm("/powerOff", "2026-04-01"), "").status,
        501
    );

    let model = machine(&group);
    let put = request("PUT", &item, &model.to_string());
    assert_eq!(put.status, 201, "{}", put.text());
    let status = poll(&put, "azure-asyncoperation");
    assert_eq!(status.status, 200, "{}", status.text());
    assert_eq!(status.json()["status"], "Succeeded");
    assert!(put.header("location").is_none());

    let read = request("GET", &vm("", "2026-03-01"), "");
    assert_eq!(read.status, 200, "{}", read.text());
    let document = read.json();
    checks_saved(&document, &collection, &model);
    assert!(document["properties"].get("instanceView").is_none());
    changes_power(&request, &poll, &collection);
    refuses_unproven(
        &request,
        &collection,
        &model,
        &format!("{group}?api-version=2024-11-01"),
    );
    let listed = request("GET", &list, "");
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!(listed.json()["value"], json!([document]));

    let deleted = request("DELETE", &item, "");
    assert_eq!(deleted.status, 202, "{}", deleted.text());
    assert_eq!(
        poll(&deleted, "azure-asyncoperation").json()["status"],
        "Succeeded"
    );
    assert_eq!(poll(&deleted, "location").status, 200);
    assert_eq!(request("GET", &item, "").status, 404);
    assert_eq!(
        request("GET", &vm("/instanceView", "2026-04-01"), "").status,
        501
    );
    assert_eq!(request("GET", &list, "").json()["value"], json!([]));
    assert_eq!(request("DELETE", &item, "").status, 204);
}

/// A Linux virtual machine model in `eastus` and zone 2 with a network interface in `group`, the
/// fields `Azure.ResourceManager.Compute` sends for one.
fn machine(group: &str) -> Value {
    json!({
        "location":"eastus", "zones":["2"], "tags":{"tier":"web"},
        "properties":{
            "hardwareProfile":{"vmSize":"Standard_D2s_v3"},
            "storageProfile":{"imageReference":{"publisher":"Canonical","offer":"ubuntu-24_04-lts",
                "sku":"server","version":"latest"},
                "osDisk":{"createOption":"FromImage","managedDisk":{"storageAccountType":"Standard_LRS"}}},
            "osProfile":{"computerName":"web","adminUsername":"dev","linuxConfiguration":{
                "disablePasswordAuthentication":true,"ssh":{"publicKeys":[{
                    "path":"/home/dev/.ssh/authorized_keys","keyData":crate::support::authority::random()
                }]}}},
            "networkProfile":{"networkInterfaces":[{
                "id":format!("{group}/providers/Microsoft.Network/networkInterfaces/web"),
                "properties":{"primary":true}
            }]}
        }
    })
}

/// Checks the saved machine `web` in `collection` against the `model` its PUT sent.
fn checks_saved(document: &Value, collection: &str, model: &Value) {
    assert_eq!(
        document["id"],
        format!("{collection}/web").as_str(),
        "{document}"
    );
    assert_eq!(document["type"], "Microsoft.Compute/virtualMachines");
    assert_eq!(document["location"], "eastus");
    assert_eq!(document["zones"], json!(["2"]));
    assert_eq!(document["tags"], model["tags"]);
    assert_eq!(document["properties"]["provisioningState"], "Succeeded");
    assert_eq!(
        document["properties"]["hardwareProfile"]["vmSize"],
        "Standard_D2s_v3"
    );
}

/// Checks that the new machine `web` runs, through the instance view and `$expand=instanceView`,
/// then powers it off, deallocates it and starts it, and checks each operation's links and the
/// power state the instance view reports after it.
fn changes_power(
    request: &dyn Fn(&str, &str, &str) -> Answer,
    poll: &dyn Fn(&Answer, &str) -> Answer,
    collection: &str,
) {
    let view = format!("{collection}/web/instanceView?api-version=2026-04-01");
    assert_eq!(power(&request("GET", &view, "")), "PowerState/running");
    let expanded = request(
        "GET",
        &format!("{collection}/web?api-version=2026-04-01&$expand=instanceView"),
        "",
    );
    assert_eq!(expanded.status, 200, "{}", expanded.text());
    let statuses = &expanded.json()["properties"]["instanceView"]["statuses"];
    assert_eq!(
        statuses[0]["code"], "ProvisioningState/succeeded",
        "{statuses}"
    );
    assert_eq!(statuses[1]["code"], "PowerState/running", "{statuses}");
    for (action, expected) in [
        ("powerOff?skipShutdown=true&", "PowerState/stopped"),
        ("deallocate?", "PowerState/deallocated"),
        ("start?", "PowerState/running"),
    ] {
        let path = format!("{collection}/web/{action}api-version=2026-04-01");
        let accepted = request("POST", &path, "");
        assert_eq!(accepted.status, 202, "{action}: {}", accepted.text());
        assert_eq!(
            poll(&accepted, "azure-asyncoperation").json()["status"],
            "Succeeded"
        );
        assert_eq!(poll(&accepted, "location").status, 200, "{action}");
        assert_eq!(power(&request("GET", &view, "")), expected, "{action}");
    }
}

/// The `PowerState/*` code in an instance view answer.
fn power(view: &Answer) -> String {
    assert_eq!(view.status, 200, "{}", view.text());
    let statuses = view.json()["statuses"].clone();
    assert_eq!(
        statuses[0]["code"], "ProvisioningState/succeeded",
        "{statuses}"
    );
    statuses
        .as_array()
        .and_then(|all| {
            all.iter()
                .find_map(|status| status["code"].as_str()?.strip_prefix("PowerState/"))
        })
        .map(|state| format!("PowerState/{state}"))
        .expect("a power state")
}

/// The PUTs, actions and group delete that no source answers get `501` and change nothing: an
/// unmodeled field, a new location or zone for the running machine `web`, a power off after
/// deallocation, and a delete of the group that holds `web`. Then a PUT replaces the stopped
/// machine's tags and size, which keeps it stopped, and another restores `model`.
fn refuses_unproven(
    request: &dyn Fn(&str, &str, &str) -> Answer,
    collection: &str,
    model: &Value,
    group_delete: &str,
) {
    let item = format!("{collection}/web?api-version=2026-04-01");
    let mut extended = model.clone();
    extended["properties"]["diagnosticsProfile"] = json!({"bootDiagnostics":{"enabled":true}});
    let moved = |field: &str, value: Value| {
        let mut changed = model.clone();
        changed[field] = value;
        changed
    };
    for (path, body, named) in [
        (
            format!("{collection}/web-extended?api-version=2026-04-01"),
            extended,
            "diagnosticsProfile",
        ),
        (item.clone(), moved("location", json!("westus")), "location"),
        (item.clone(), moved("zones", json!(["1"])), "zones"),
    ] {
        let refused = request("PUT", &path, &body.to_string());
        assert_eq!(refused.status, 501, "{named}: {}", refused.text());
        assert!(refused.text().contains(named), "{}", refused.text());
    }
    let held = request("DELETE", group_delete, "");
    assert_eq!(held.status, 501, "{}", held.text());
    let action = |name: &str| {
        request(
            "POST",
            &format!("{collection}/web/{name}?api-version=2026-04-01"),
            "",
        )
        .status
    };
    assert_eq!(action("deallocate"), 202);
    assert_eq!(action("powerOff"), 501);
    let view = format!("{collection}/web/instanceView?api-version=2026-04-01");
    assert_eq!(power(&request("GET", &view, "")), "PowerState/deallocated");
    assert_eq!(action("start"), 202);
    let read = request("GET", &item, "").json();
    assert_eq!(
        (&read["location"], &read["zones"]),
        (&model["location"], &model["zones"])
    );
    assert_eq!(action("powerOff"), 202);
    let mut replaced = model.clone();
    replaced["tags"] = json!({"tier":"api"});
    replaced["properties"]["hardwareProfile"]["vmSize"] = json!("Standard_D4s_v3");
    let put = request("PUT", &item, &replaced.to_string());
    assert_eq!(put.status, 200, "{}", put.text());
    let read = request("GET", &item, "").json();
    assert_eq!(read["tags"], replaced["tags"]);
    assert_eq!(
        read["properties"]["hardwareProfile"]["vmSize"],
        "Standard_D4s_v3"
    );
    assert_eq!(power(&request("GET", &view, "")), "PowerState/stopped");
    assert_eq!(action("start"), 202);
    let put = request("PUT", &item, &model.to_string());
    assert_eq!(put.status, 200, "{}", put.text());
}
