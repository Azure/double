//! The HTTP tests of the `virtual-network` service. The service registry lists this file among the
//! service's paths, so its build adds its tests here without changing the shared list of test
//! modules in `main.rs`.
//!
//! Each test starts an instance, imports a tenant that owns one subscription, gets a Resource
//! Manager token from the instance's sign-in authority, creates resource groups, and sends the
//! `Microsoft.Network` requests at api-version 2026-05-01 to the Resource Manager listener.

use serde_json::{Value, json};

use crate::support::authority::{Answer, form, random, send};
use crate::support::instance::Instance;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const VERSION: &str = "2026-05-01";

/// Resource Manager on an instance, with a tenant that owns [`SUBSCRIPTION`], the resource groups
/// `rg-vnet` and `rg-other`, and a token for it from the instance's sign-in authority.
struct Arm {
    server: Instance,
    token: String,
}

impl Arm {
    fn start() -> Self {
        let server = Instance::start(BIN, &[]);
        let secret = random();
        let tenant = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "applications": [{"id": CLIENT, "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": "77777777-7777-4777-8777-777777777777", "appId": CLIENT},
                {"id": "88888888-8888-4888-8888-888888888888", "appId": ARM_APP,
                    "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                        "https://management.azure.com"]}],
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First",
                "state": "Enabled"}]
        });
        let imported = server.call(
            "POST",
            "/api/management/tenants",
            None,
            Some(&json!({"document": tenant}).to_string()),
        );
        assert_eq!(imported.status, 200, "{}", imported.text());
        let issued = send(
            server.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &secret),
                ("scope", "https://management.azure.com/.default"),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        let token = issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned();
        let arm = Self { server, token };
        for group in ["rg-vnet", "rg-other"] {
            let created = arm.send(
                "PUT",
                &format!(
                    "/subscriptions/{SUBSCRIPTION}/resourcegroups/{group}?api-version=2024-11-01"
                ),
                &json!({"location": "westus"}),
            );
            assert_eq!(created.status, 201, "{}", created.body);
        }
        arm
    }

    /// Sends a request with the token, and returns the answer.
    fn send(&self, method: &str, path: &str, body: &Value) -> Answer {
        let bearer = format!("Bearer {}", self.token);
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        send(
            self.server.endpoint("resourceManager"),
            method,
            path,
            &body,
            &[("Authorization", &bearer), ("Accept", "application/json")],
        )
    }

    /// Sends a request at the pinned api-version to the network `network` of group `group`, or to
    /// `rest` under it, such as `/subnets/subnet-a`.
    fn network(
        &self,
        method: &str,
        group: &str,
        network: &str,
        rest: &str,
        body: &Value,
    ) -> Answer {
        self.send(
            method,
            &format!("{}{rest}?api-version={VERSION}", network_id(group, network)),
            body,
        )
    }

    /// Follows the `Azure-AsyncOperation` link of `answer`, and returns the status it reports.
    fn poll(&self, answer: &Answer) -> Value {
        let link = answer
            .header("azure-asyncoperation")
            .unwrap_or_else(|| panic!("an Azure-AsyncOperation header: {:?}", answer.headers));
        let origin = self
            .server
            .endpoint("resourceManager")
            .trim_end_matches('/');
        let path = link
            .strip_prefix(origin)
            .unwrap_or_else(|| panic!("{link} is on {origin}"));
        assert!(
            path.starts_with(&format!(
                "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Network/locations/westus/operations/"
            )),
            "{path}"
        );
        assert!(path.ends_with(&format!("?api-version={VERSION}")), "{path}");
        let polled = self.send("GET", path, &Value::Null);
        assert_eq!(polled.status, 200, "{}", polled.body);
        polled.json()
    }
}

fn network_id(group: &str, network: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.Network/virtualNetworks/{network}"
    )
}

fn network_body(prefix: &str, subnets: &[(&str, &str)], tags: &Value) -> Value {
    let subnets: Vec<Value> = subnets
        .iter()
        .map(|(name, prefix)| json!({"name": name, "properties": {"addressPrefix": prefix}}))
        .collect();
    json!({
        "location": "westus",
        "tags": tags,
        "properties": {"addressSpace": {"addressPrefixes": [prefix]}, "subnets": subnets},
    })
}

/// The subnets of a network or a list, by name and address prefix, in name order.
fn subnets(listed: &Value) -> Vec<(String, String)> {
    let mut subnets: Vec<(String, String)> = listed
        .as_array()
        .expect("a list of subnets")
        .iter()
        .map(|subnet| {
            (
                subnet["name"].as_str().expect("a name").to_owned(),
                subnet["properties"]["addressPrefix"]
                    .as_str()
                    .expect("an address prefix")
                    .to_owned(),
            )
        })
        .collect();
    subnets.sort();
    subnets
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(name, prefix)| ((*name).to_owned(), (*prefix).to_owned()))
        .collect()
}

#[track_caller]
fn assert_refused(answer: &Answer, status: u16, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.body);
    assert_eq!(answer.json()["error"]["code"], code, "{}", answer.body);
    assert!(
        answer.json()["error"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty()),
        "{}",
        answer.body
    );
}

// covers: virtual-network VirtualNetworks_CreateOrUpdate
// covers: virtual-network VirtualNetworks_Get
#[test]
fn a_network_with_two_subnets_is_created_through_its_operation_and_read_back() {
    let arm = Arm::start();
    let body = network_body(
        "10.0.0.0/16",
        &[("subnet-a", "10.0.0.0/24"), ("subnet-b", "10.0.1.0/24")],
        &json!({"env": "test"}),
    );

    let created = arm.network("PUT", "rg-vnet", "vnet-1", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(arm.poll(&created), json!({"status": "Succeeded"}));

    let read = arm.network("GET", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_eq!(read.status, 200, "{}", read.body);
    let network = read.json();
    let id = network_id("rg-vnet", "vnet-1");
    assert_eq!(network["name"], "vnet-1");
    assert_eq!(network["id"], id.as_str());
    assert_eq!(network["type"], "Microsoft.Network/virtualNetworks");
    assert_eq!(network["location"], "westus");
    assert_eq!(network["tags"], json!({"env": "test"}));
    assert_eq!(
        network["properties"]["addressSpace"]["addressPrefixes"],
        json!(["10.0.0.0/16"])
    );
    assert_eq!(network["properties"]["provisioningState"], "Succeeded");
    assert!(
        network["etag"]
            .as_str()
            .is_some_and(|etag| !etag.is_empty())
    );
    assert_eq!(
        subnets(&network["properties"]["subnets"]),
        pairs(&[("subnet-a", "10.0.0.0/24"), ("subnet-b", "10.0.1.0/24")])
    );
    for subnet in network["properties"]["subnets"]
        .as_array()
        .expect("subnets")
    {
        assert_eq!(
            subnet["id"],
            format!("{id}/subnets/{}", subnet["name"].as_str().expect("a name")).as_str()
        );
    }

    // A second PUT replaces the network and keeps its identity.
    let replaced = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "",
        &network_body("10.0.0.0/16", &[("subnet-a", "10.0.0.0/24")], &json!({})),
    );
    assert_eq!(replaced.status, 200, "{}", replaced.body);
    assert_eq!(arm.poll(&replaced), json!({"status": "Succeeded"}));
    let replaced = replaced.json();
    assert_eq!(
        replaced["properties"]["resourceGuid"],
        network["properties"]["resourceGuid"]
    );
    assert_ne!(replaced["etag"], network["etag"]);
    assert_eq!(
        subnets(&replaced["properties"]["subnets"]),
        pairs(&[("subnet-a", "10.0.0.0/24")])
    );

    let missing = arm.network("GET", "rg-vnet", "vnet-missing", "", &Value::Null);
    assert_refused(&missing, 404, "ResourceNotFound");
}

// covers: virtual-network VirtualNetworks_List
// covers: virtual-network VirtualNetworks_ListAll
#[test]
fn networks_are_listed_by_resource_group_and_by_subscription() {
    let arm = Arm::start();
    for (group, name, prefix) in [
        ("rg-vnet", "vnet-1", "10.0.0.0/16"),
        ("rg-other", "vnet-2", "10.1.0.0/16"),
    ] {
        let created = arm.network(
            "PUT",
            group,
            name,
            "",
            &network_body(prefix, &[], &json!({})),
        );
        assert_eq!(created.status, 201, "{}", created.body);
    }
    let names = |answer: &Answer| {
        assert_eq!(answer.status, 200, "{}", answer.body);
        let listed = answer.json();
        assert!(listed["nextLink"].is_null(), "{listed}");
        let mut names: Vec<(String, String)> = listed["value"]
            .as_array()
            .expect("a value list")
            .iter()
            .map(|network| {
                (
                    network["name"].as_str().expect("a name").to_owned(),
                    network["properties"]["addressSpace"]["addressPrefixes"][0]
                        .as_str()
                        .expect("a prefix")
                        .to_owned(),
                )
            })
            .collect();
        names.sort();
        names
    };

    let in_group = arm.send(
        "GET",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/rg-vnet/providers/Microsoft.Network/virtualNetworks?api-version={VERSION}"
        ),
        &Value::Null,
    );
    assert_eq!(names(&in_group), pairs(&[("vnet-1", "10.0.0.0/16")]));

    let in_subscription = arm.send(
        "GET",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Network/virtualNetworks?api-version={VERSION}"
        ),
        &Value::Null,
    );
    assert_eq!(
        names(&in_subscription),
        pairs(&[("vnet-1", "10.0.0.0/16"), ("vnet-2", "10.1.0.0/16")])
    );
}

// covers: virtual-network VirtualNetworks_UpdateTags
#[test]
fn updating_tags_changes_only_the_tags() {
    let arm = Arm::start();
    let created = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "",
        &network_body(
            "10.0.0.0/16",
            &[("subnet-a", "10.0.0.0/24")],
            &json!({"env": "dev"}),
        ),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let before = created.json();

    let updated = arm.network(
        "PATCH",
        "rg-vnet",
        "vnet-1",
        "",
        &json!({"tags": {"env": "test"}}),
    );
    assert_eq!(updated.status, 200, "{}", updated.body);
    assert_eq!(updated.json()["tags"], json!({"env": "test"}));

    let read = arm
        .network("GET", "rg-vnet", "vnet-1", "", &Value::Null)
        .json();
    assert_eq!(read["tags"], json!({"env": "test"}));
    for field in ["name", "location"] {
        assert_eq!(read[field], before[field]);
    }
    assert_eq!(
        read["properties"]["addressSpace"],
        before["properties"]["addressSpace"]
    );
    assert_eq!(
        subnets(&read["properties"]["subnets"]),
        pairs(&[("subnet-a", "10.0.0.0/24")])
    );

    let missing = arm.network("PATCH", "rg-vnet", "vnet-missing", "", &json!({"tags": {}}));
    assert_refused(&missing, 404, "ResourceNotFound");
}

// covers: virtual-network Subnets_CreateOrUpdate
// covers: virtual-network Subnets_Get
// covers: virtual-network Subnets_List
#[test]
fn a_subnet_is_added_read_and_listed_with_the_network() {
    let arm = Arm::start();
    let created = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "",
        &network_body(
            "10.0.0.0/16",
            &[("subnet-a", "10.0.0.0/24"), ("subnet-b", "10.0.1.0/24")],
            &Value::Null,
        ),
    );
    assert_eq!(created.status, 201, "{}", created.body);

    let added = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-c",
        &json!({"properties": {"addressPrefix": "10.0.2.0/24"}}),
    );
    assert_eq!(added.status, 201, "{}", added.body);
    assert_eq!(arm.poll(&added), json!({"status": "Succeeded"}));

    let read = arm.network(
        "GET",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-c",
        &Value::Null,
    );
    assert_eq!(read.status, 200, "{}", read.body);
    let subnet = read.json();
    assert_eq!(subnet["name"], "subnet-c");
    assert_eq!(
        subnet["id"],
        format!("{}/subnets/subnet-c", network_id("rg-vnet", "vnet-1")).as_str()
    );
    assert_eq!(subnet["properties"]["addressPrefix"], "10.0.2.0/24");
    assert_eq!(subnet["properties"]["provisioningState"], "Succeeded");

    let expected = pairs(&[
        ("subnet-a", "10.0.0.0/24"),
        ("subnet-b", "10.0.1.0/24"),
        ("subnet-c", "10.0.2.0/24"),
    ]);
    let listed = arm.network("GET", "rg-vnet", "vnet-1", "/subnets", &Value::Null);
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(subnets(&listed.json()["value"]), expected);
    let network = arm
        .network("GET", "rg-vnet", "vnet-1", "", &Value::Null)
        .json();
    assert_eq!(subnets(&network["properties"]["subnets"]), expected);

    // A second PUT of the subnet updates it.
    let updated = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-c",
        &json!({"properties": {"addressPrefix": "10.0.3.0/24"}}),
    );
    assert_eq!(updated.status, 200, "{}", updated.body);
    assert_eq!(updated.json()["properties"]["addressPrefix"], "10.0.3.0/24");

    let orphan = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-missing",
        "/subnets/subnet-a",
        &json!({"properties": {"addressPrefix": "10.0.0.0/24"}}),
    );
    assert_refused(&orphan, 404, "ResourceNotFound");
}

// covers: virtual-network Subnets_Delete
// covers: virtual-network VirtualNetworks_Delete
#[test]
fn deleting_a_subnet_and_then_the_network_leaves_neither_readable() {
    let arm = Arm::start();
    let created = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "",
        &network_body(
            "10.0.0.0/16",
            &[("subnet-a", "10.0.0.0/24"), ("subnet-c", "10.0.2.0/24")],
            &Value::Null,
        ),
    );
    assert_eq!(created.status, 201, "{}", created.body);

    let deleted = arm.network(
        "DELETE",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-c",
        &Value::Null,
    );
    assert_eq!(deleted.status, 200, "{}", deleted.body);
    let gone = arm.network(
        "GET",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-c",
        &Value::Null,
    );
    assert_refused(&gone, 404, "NotFound");
    let again = arm.network(
        "DELETE",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-c",
        &Value::Null,
    );
    assert_eq!(again.status, 204, "{}", again.body);
    let listed = arm.network("GET", "rg-vnet", "vnet-1", "/subnets", &Value::Null);
    assert_eq!(
        subnets(&listed.json()["value"]),
        pairs(&[("subnet-a", "10.0.0.0/24")])
    );

    let deleted = arm.network("DELETE", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_eq!(deleted.status, 200, "{}", deleted.body);
    let gone = arm.network("GET", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_refused(&gone, 404, "ResourceNotFound");
    let subnet = arm.network(
        "GET",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-a",
        &Value::Null,
    );
    assert_refused(&subnet, 404, "ResourceNotFound");
    let again = arm.network("DELETE", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_eq!(again.status, 204, "{}", again.body);
    let listed = arm.send(
        "GET",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Network/virtualNetworks?api-version={VERSION}"
        ),
        &Value::Null,
    );
    assert_eq!(listed.json()["value"], json!([]));
}

/// The codes, messages and empty `details` are Azure's recorded answers: an overlap in
/// <https://github.com/Azure/azure-powershell/blob/3106774b82c859dc6445f7e1dc0f0f99ff6bd69f/src/Network/Network.Test/SessionRecords/Commands.Network.Test.ScenarioTests.NetworkCloudExceptionTests/TestIntersectAddressSpace.json>,
/// and a range outside the address space in
/// <https://github.com/Azure/azclips/blob/6a9400d7a08c1770916c2f7f9421efc6144981ce/tests/Scenario.Tests/Compute/Records/VMNetworkScenarioTests/SubnetOutsideAddressPrefixes_IsRejectedByArm.json>.
#[test]
fn a_subnet_outside_the_network_or_overlapping_another_is_refused() {
    let arm = Arm::start();
    let first = [("subnet-a", "10.0.0.0/24"), ("subnet-b", "10.0.1.0/24")];
    let created = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "",
        &network_body("10.0.0.0/16", &first, &Value::Null),
    );
    assert_eq!(created.status, 201, "{}", created.body);

    for (subnet, prefix, code, reason) in [
        (
            "subnet-out",
            "192.168.0.0/24",
            "NetcfgSubnetRangeOutsideVnet",
            "is outside the IP address range of virtual network 'vnet-1'.",
        ),
        (
            "subnet-overlap",
            "10.0.0.128/25",
            "NetcfgSubnetRangesOverlap",
            "overlaps with that of an existing subnet in virtual network 'vnet-1'.",
        ),
    ] {
        let expected = json!({"error": {
            "code": code,
            "message": format!("Subnet '{subnet}' is not valid because its IP address range {reason}"),
            "details": [],
        }});
        let alone = arm.network(
            "PUT",
            "rg-vnet",
            "vnet-1",
            &format!("/subnets/{subnet}"),
            &json!({"properties": {"addressPrefix": prefix}}),
        );
        let inline = arm.network(
            "PUT",
            "rg-vnet",
            "vnet-1",
            "",
            &network_body(
                "10.0.0.0/16",
                &[first[0], first[1], (subnet, prefix)],
                &Value::Null,
            ),
        );
        for refused in [alone, inline] {
            assert_eq!(refused.status, 400, "{}", refused.body);
            assert_eq!(refused.json(), expected);
        }
    }
    let listed = arm.network("GET", "rg-vnet", "vnet-1", "/subnets", &Value::Null);
    assert_eq!(subnets(&listed.json()["value"]), pairs(&first));
}

/// Microsoft documents what each form of `properties.subnets` does to an existing network:
/// <https://techcommunity.microsoft.com/blog/azurenetworkingblog/azure-virtual-network-now-supports-updates-without-subnet-property/4067952>.
#[test]
fn an_update_without_subnets_keeps_them_and_an_empty_or_null_list_deletes_them() {
    let arm = Arm::start();
    let first = [("subnet-a", "10.0.0.0/24")];
    let without = |prefix: &str| {
        json!({"location": "westus",
            "properties": {"addressSpace": {"addressPrefixes": [prefix]}}})
    };
    for cleared in [json!([]), Value::Null] {
        let filled = arm.network(
            "PUT",
            "rg-vnet",
            "vnet-1",
            "",
            &network_body("10.0.0.0/16", &first, &Value::Null),
        );
        assert!(matches!(filled.status, 200 | 201), "{}", filled.body);

        let kept = arm.network("PUT", "rg-vnet", "vnet-1", "", &without("10.0.0.0/8"));
        assert_eq!(kept.status, 200, "{}", kept.body);
        assert_eq!(
            subnets(&kept.json()["properties"]["subnets"]),
            pairs(&first)
        );

        // A subnet the update keeps must still fit the address space it sets.
        let refused = arm.network("PUT", "rg-vnet", "vnet-1", "", &without("10.1.0.0/16"));
        assert_refused(&refused, 400, "NetcfgSubnetRangeOutsideVnet");

        let mut body = without("10.0.0.0/16");
        body["properties"]["subnets"] = cleared;
        let emptied = arm.network("PUT", "rg-vnet", "vnet-1", "", &body);
        assert_eq!(emptied.status, 200, "{}", emptied.body);
        assert_eq!(emptied.json()["properties"]["subnets"], json!([]));
    }
}

/// The body is one that Azure PowerShell sends, and the fields of the answer are those Azure
/// returns to it, recorded in `TestIntersectAddressSpace.json`.
#[test]
fn a_client_that_sends_every_default_gets_azures_fields_back() {
    let arm = Arm::start();
    let body = json!({
        "location": "West US",
        "properties": {
            "addressSpace": {"addressPrefixes": ["10.0.0.0/8"]},
            "dhcpOptions": {"dnsServers": []},
            "subnets": [{"name": "subnet-a", "id": null, "properties": {
                "addressPrefix": "10.0.1.0/24", "addressPrefixes": ["10.0.1.0/24"],
                "serviceEndpoints": [], "serviceEndpointPolicies": [], "ipAllocations": [],
                "delegations": [], "privateEndpointNetworkPolicies": "Disabled",
                "privateLinkServiceNetworkPolicies": "Enabled",
                "applicationGatewayIPConfigurations": []}}],
            "virtualNetworkPeerings": [], "enableDdosProtection": false, "ipAllocations": [],
        },
    });
    let created = arm.network("PUT", "rg-vnet", "vnet-1", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(arm.poll(&created), json!({"status": "Succeeded"}));
    let network = created.json();
    assert_eq!(network["location"], "westus");
    assert_eq!(network["properties"]["virtualNetworkPeerings"], json!([]));
    assert_eq!(network["properties"]["enableDdosProtection"], json!(false));
    let subnet = &network["properties"]["subnets"][0];
    assert_eq!(subnet["properties"]["delegations"], json!([]));
    assert_eq!(
        subnet["properties"]["privateEndpointNetworkPolicies"],
        "Disabled"
    );
    assert_eq!(
        subnet["properties"]["privateLinkServiceNetworkPolicies"],
        "Enabled"
    );

    // Each write gives the network and every subnet one new etag.
    assert_eq!(subnet["etag"], network["etag"]);
    let added = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "/subnets/subnet-b",
        &json!({"properties": {"addressPrefix": "10.0.2.0/24"}}),
    );
    assert_eq!(added.status, 201, "{}", added.body);
    let read = arm
        .network("GET", "rg-vnet", "vnet-1", "", &Value::Null)
        .json();
    assert_ne!(read["etag"], network["etag"]);
    assert_eq!(added.json()["etag"], read["etag"]);
    for subnet in read["properties"]["subnets"].as_array().expect("subnets") {
        assert_eq!(subnet["etag"], read["etag"]);
    }

    // A client can send back what it read.
    let sent_back = arm.network("PUT", "rg-vnet", "vnet-1", "", &read);
    assert_eq!(sent_back.status, 200, "{}", sent_back.body);
    assert_eq!(
        sent_back.json()["properties"]["subnets"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
}

/// What the service can't honor gets `501` with the setting's name, never a silent success.
#[test]
fn a_setting_or_query_the_service_does_not_honor_is_named_in_a_501() {
    let arm = Arm::start();
    for (subnet, named) in [
        (
            json!({"addressPrefix": "10.0.0.0/24", "defaultOutboundAccess": false}),
            "properties.subnets[].properties.defaultOutboundAccess",
        ),
        (
            json!({"addressPrefix": "10.0.0.0/24", "privateEndpointNetworkPolicies": "Enabled"}),
            "properties.subnets[].properties.privateEndpointNetworkPolicies",
        ),
        (
            json!({"addressPrefixes": ["10.0.0.0/24", "10.0.1.0/24"]}),
            "properties.subnets[].properties.addressPrefixes",
        ),
        (json!({"addressPrefix": "10.0.0.0/30"}), "10.0.0.0/30"),
    ] {
        let refused = arm.network(
            "PUT",
            "rg-vnet",
            "vnet-1",
            "",
            &json!({"location": "westus", "properties": {
                "addressSpace": {"addressPrefixes": ["10.0.0.0/16"]},
                "subnets": [{"name": "subnet-a", "properties": subnet}]}}),
        );
        assert_refused(&refused, 501, "NotImplemented");
        assert!(refused.body.contains(named), "{}", refused.body);
    }
    for (space, status, code) in [
        (json!(["169.254.1.0/24"]), 501, "NotImplemented"),
        (json!(["0.0.0.0/0"]), 501, "NotImplemented"),
        (json!(["10.0.0.0/8", "10.1.0.0/16"]), 501, "NotImplemented"),
        (json!(["10.0.0.0/16", 7]), 400, "InvalidRequestContent"),
    ] {
        let refused = arm.network(
            "PUT",
            "rg-vnet",
            "vnet-1",
            "",
            &json!({"location": "westus",
                "properties": {"addressSpace": {"addressPrefixes": space}}}),
        );
        assert_refused(&refused, status, code);
    }
    let missing = arm.network("GET", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(
        missing.json()["error"]["message"],
        "The Resource 'Microsoft.Network/virtualNetworks/vnet-1' under resource group 'rg-vnet' was not found. For more details please go to https://aka.ms/ARMResourceNotFoundFix"
    );
    let expanded = arm.send(
        "GET",
        &format!(
            "{}?api-version={VERSION}&$expand=subnets/ipConfigurations",
            network_id("rg-vnet", "vnet-1")
        ),
        &Value::Null,
    );
    assert_refused(&expanded, 501, "NotImplemented");
    assert!(expanded.body.contains("$expand"), "{}", expanded.body);
}

#[test]
fn another_api_version_is_refused_before_the_network_is_read() {
    let arm = Arm::start();
    let answer = arm.send(
        "GET",
        &format!("{}?api-version=2024-05-01", network_id("rg-vnet", "vnet-1")),
        &Value::Null,
    );
    assert_refused(&answer, 400, "UnsupportedApiVersion");
}

#[test]
fn a_group_that_holds_a_network_keeps_it_until_the_network_is_deleted() {
    let arm = Arm::start();
    let created = arm.network(
        "PUT",
        "rg-vnet",
        "vnet-1",
        "",
        &network_body("10.0.0.0/16", &[], &Value::Null),
    );
    assert_eq!(created.status, 201, "{}", created.body);

    let group =
        format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/rg-vnet?api-version=2024-11-01");
    let held = arm.send("DELETE", &group, &Value::Null);
    assert_refused(&held, 501, "NotImplemented");
    let kept = arm.network("GET", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_eq!(kept.status, 200, "{}", kept.body);

    let deleted = arm.network("DELETE", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_eq!(deleted.status, 200, "{}", deleted.body);
    let emptied = arm.send("DELETE", &group, &Value::Null);
    assert_eq!(emptied.status, 202, "{}", emptied.body);
}

/// Resource Manager compares names without regard to case, and a network keeps the names and the
/// region it was created with.
#[test]
fn a_network_is_found_by_its_name_in_any_case_and_stays_in_its_region() {
    let arm = Arm::start();
    let first = [("subnet-a", "10.0.0.0/24")];
    let body = network_body("10.0.0.0/16", &first, &Value::Null);
    let created = arm.network("PUT", "rg-vnet", "vnet-1", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);

    let updated = arm.network("PUT", "RG-VNET", "VNET-1", "", &body);
    assert_eq!(updated.status, 200, "{}", updated.body);
    assert_eq!(updated.json()["id"], created.json()["id"]);
    let subnet = arm.network(
        "GET",
        "RG-VNET",
        "VNET-1",
        "/subnets/SUBNET-A",
        &Value::Null,
    );
    assert_eq!(subnet.status, 200, "{}", subnet.body);
    assert_eq!(subnet.json()["name"], "subnet-a");

    let mut moved = body.clone();
    moved["location"] = json!("eastus");
    let refused = arm.network("PUT", "rg-vnet", "vnet-1", "", &moved);
    assert_refused(&refused, 501, "NotImplemented");
    assert!(refused.body.contains("eastus"), "{}", refused.body);
    let kept = arm.network("GET", "rg-vnet", "vnet-1", "", &Value::Null);
    assert_eq!(kept.json()["location"], "westus");
    assert_eq!(kept.json()["etag"], updated.json()["etag"]);
}

#[test]
fn an_operation_that_no_write_started_is_not_found() {
    let arm = Arm::start();
    let missing = arm.send(
        "GET",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Network/locations/westus/operations/99999999-9999-4999-8999-999999999999?api-version={VERSION}"
        ),
        &Value::Null,
    );
    assert_refused(&missing, 404, "NotFound");
}

/// Writes of different subnets that arrive together are all kept, and the list has them in the
/// order the network does.
#[test]
fn subnets_written_at_the_same_time_are_all_kept() {
    let arm = Arm::start();
    let mut body = network_body(
        "10.0.0.0/16",
        &[("subnet-z", "10.0.255.0/24")],
        &Value::Null,
    );
    body["properties"]["addressSpace"]["addressPrefixes"] = json!(["10.0.0.0/16", "fd00::/48"]);
    let created = arm.network("PUT", "rg-vnet", "vnet-1", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);

    let mut expected = vec![("subnet-z".to_owned(), "10.0.255.0/24".to_owned())];
    for position in 0..8 {
        expected.push((
            format!("subnet-{position}"),
            if position % 2 == 0 {
                format!("10.0.{position}.0/24")
            } else {
                format!("fd00:0:0:{position}::/64")
            },
        ));
    }
    let origin = arm.server.endpoint("resourceManager");
    let bearer = format!("Bearer {}", arm.token);
    std::thread::scope(|scope| {
        for (name, prefix) in &expected[1..] {
            let bearer = &bearer;
            scope.spawn(move || {
                let added = send(
                    origin,
                    "PUT",
                    &format!(
                        "{}/subnets/{name}?api-version={VERSION}",
                        network_id("rg-vnet", "vnet-1")
                    ),
                    &json!({"properties": {"addressPrefix": prefix}}).to_string(),
                    &[("Authorization", bearer), ("Accept", "application/json")],
                );
                assert_eq!(added.status, 201, "{}", added.body);
                assert_eq!(added.json()["name"], *name);
            });
        }
    });
    let listed = arm
        .network("GET", "rg-vnet", "vnet-1", "/subnets", &Value::Null)
        .json();
    let network = arm
        .network("GET", "rg-vnet", "vnet-1", "", &Value::Null)
        .json();
    assert_eq!(listed["value"], network["properties"]["subnets"]);
    assert_eq!(listed["value"][0]["name"], "subnet-z");
    expected.sort();
    assert_eq!(subnets(&listed["value"]), expected);
}
