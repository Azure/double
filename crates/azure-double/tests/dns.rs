//! The HTTP tests of the `dns` service: Azure DNS zones and record sets on the Resource Manager
//! listener at api-version 2018-05-01. Each test signs in to the instance's authority, creates a
//! resource group through Resource Manager, and sends the operations' requests as the released
//! `Azure.ResourceManager.Dns` 1.1.1 client sends them.

use serde_json::{Value, json};

use crate::support::authority::{Answer, form, random, send};
use crate::support::instance::Instance;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const GROUP: &str = "dns-group";
const OTHER_GROUP: &str = "other-dns-group";
const VERSION: &str = "api-version=2018-05-01";

/// Resource Manager on an instance, with a tenant that owns [`SUBSCRIPTION`], the resource groups
/// [`GROUP`] and [`OTHER_GROUP`], and a token for it from the instance's sign-in authority.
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
        for group in [GROUP, OTHER_GROUP] {
            let created = arm.send(
                "PUT",
                &format!(
                    "/subscriptions/{SUBSCRIPTION}/resourcegroups/{group}?api-version=2024-11-01"
                ),
                &json!({"location": "westus"}),
                &[],
            );
            assert_eq!(created.status, 201, "{}", created.body);
        }
        arm
    }

    /// Sends a request with the token and `headers`.
    fn send(&self, method: &str, path: &str, body: &Value, headers: &[(&str, &str)]) -> Answer {
        let bearer = format!("Bearer {}", self.token);
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let mut all = vec![
            ("Authorization", bearer.as_str()),
            ("Accept", "application/json"),
        ];
        if !body.is_empty() {
            all.push(("Content-Type", "application/json"));
        }
        all.extend_from_slice(headers);
        send(
            self.server.endpoint("resourceManager"),
            method,
            path,
            &body,
            &all,
        )
    }

    /// The path, without the query, of a link the instance's Resource Manager answers.
    fn local(&self, link: &str) -> String {
        let origin = self
            .server
            .endpoint("resourceManager")
            .trim_end_matches('/');
        link.strip_prefix(origin)
            .unwrap_or_else(|| panic!("{link} is on {origin}"))
            .to_owned()
    }
}

fn zone_path(group: &str, zone: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.Network/dnsZones/{zone}"
    )
}

fn record_path(zone: &str, kind: &str, name: &str) -> String {
    format!("{}/{kind}/{name}?{VERSION}", zone_path(GROUP, zone))
}

fn create_zone(arm: &Arm, group: &str, zone: &str) -> Answer {
    arm.send(
        "PUT",
        &format!("{}?{VERSION}", zone_path(group, zone)),
        &json!({"location": "global", "tags": {"env": "test"}}),
        &[],
    )
}

fn names(list: &Answer) -> Vec<String> {
    list.json()["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .map(|item| {
            let kind = item["type"].as_str().unwrap_or_default();
            let kind = kind.rsplit('/').next().unwrap_or_default();
            format!("{kind} {}", item["name"].as_str().unwrap_or_default())
        })
        .collect()
}

// covers: dns Zones_CreateOrUpdate
// covers: dns Zones_Get
#[test]
fn zones_are_created_read_and_replaced() {
    let arm = Arm::start();
    let created = create_zone(&arm, GROUP, "contoso.example");
    assert_eq!(created.status, 201, "{}", created.body);
    let zone = created.json();
    let etag = created.header("etag").expect("an ETag").to_owned();
    assert_ne!(etag, "");
    assert_eq!(zone["etag"], etag.as_str());
    assert_eq!(zone["name"], "contoso.example");
    assert_eq!(zone["location"], "global");
    assert_eq!(zone["tags"], json!({"env": "test"}));
    assert_eq!(zone["properties"]["zoneType"], "Public");
    assert_eq!(zone["properties"]["maxNumberOfRecordSets"], 10_000);
    assert_eq!(zone["properties"]["numberOfRecordSets"], 2);
    let servers = zone["properties"]["nameServers"]
        .as_array()
        .expect("name servers");
    assert_eq!(servers.len(), 4);
    assert!(
        servers
            .iter()
            .all(|server| server.as_str().is_some_and(|server| server.ends_with('.')))
    );

    let read = arm.send(
        "GET",
        &format!("{}?{VERSION}", zone_path(GROUP, "contoso.example")),
        &Value::Null,
        &[],
    );
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(read.json(), zone);

    // A replacement keeps the record sets and changes the tags and the ETag.
    let replaced = arm.send(
        "PUT",
        &format!("{}?{VERSION}", zone_path(GROUP, "contoso.example")),
        &json!({"location": "global", "tags": {"env": "replaced"}}),
        &[],
    );
    assert_eq!(replaced.status, 200, "{}", replaced.body);
    assert_eq!(replaced.json()["tags"], json!({"env": "replaced"}));
    assert_eq!(replaced.json()["properties"]["numberOfRecordSets"], 2);
    assert_ne!(replaced.json()["etag"], etag.as_str());
}

// covers: dns Zones_ListByResourceGroup
// covers: dns Zones_List
#[test]
fn zones_are_listed_by_group_and_subscription() {
    let arm = Arm::start();
    let created = create_zone(&arm, GROUP, "contoso.example");
    assert_eq!(created.status, 201, "{}", created.body);
    let other = create_zone(&arm, OTHER_GROUP, "fabrikam.example");
    assert_eq!(other.status, 201, "{}", other.body);
    let in_group = arm.send(
        "GET",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.Network/dnsZones?{VERSION}"
        ),
        &Value::Null,
        &[],
    );
    assert_eq!(in_group.status, 200, "{}", in_group.body);
    assert_eq!(names(&in_group), ["dnszones contoso.example"]);
    assert!(in_group.json().get("nextLink").is_none());
    let in_subscription = arm.send(
        "GET",
        &format!("/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Network/dnszones?{VERSION}"),
        &Value::Null,
        &[],
    );
    assert_eq!(in_subscription.status, 200, "{}", in_subscription.body);
    assert_eq!(
        names(&in_subscription),
        ["dnszones contoso.example", "dnszones fabrikam.example"]
    );
}

// covers: dns Zones_Delete
#[test]
fn a_deleted_zone_is_gone_and_frees_its_group() {
    let arm = Arm::start();
    let created = create_zone(&arm, GROUP, "contoso.example");
    assert_eq!(created.status, 201, "{}", created.body);

    // The group that holds a zone isn't deleted, as for any provider's resource.
    let group_delete =
        format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}?api-version=2024-11-01");
    let kept = arm.send("DELETE", &group_delete, &Value::Null, &[]);
    assert_eq!(kept.status, 501, "{}", kept.body);

    let deleted = arm.send(
        "DELETE",
        &format!("{}?{VERSION}", zone_path(GROUP, "contoso.example")),
        &Value::Null,
        &[],
    );
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    assert!(deleted.header("retry-after").is_some());
    let result = arm.local(deleted.header("location").expect("a result link"));
    let finished = arm.send("GET", &result, &Value::Null, &[]);
    assert_eq!(finished.status, 200, "{}", finished.body);
    assert_eq!(finished.json(), true);
    let unknown = result.replace("dnsoperationresults/", "dnsoperationresults/0");
    assert_eq!(arm.send("GET", &unknown, &Value::Null, &[]).status, 404);
    let status = arm.local(
        deleted
            .header("azure-asyncoperation")
            .expect("a status link"),
    );
    let polled = arm.send("GET", &status, &Value::Null, &[]);
    assert_eq!(polled.status, 200, "{}", polled.body);
    assert_eq!(polled.json()["status"], "Succeeded");

    let gone = arm.send(
        "GET",
        &format!("{}?{VERSION}", zone_path(GROUP, "contoso.example")),
        &Value::Null,
        &[],
    );
    assert_eq!(gone.status, 404, "{}", gone.body);
    let message = format!(
        "The zone 'contoso.example' does not exist in resource group '{GROUP}' of subscription '{SUBSCRIPTION}'."
    );
    assert_eq!(gone.json(), json!({"code": "NotFound", "message": message}));
    let again = arm.send(
        "DELETE",
        &format!("{}?{VERSION}", zone_path(GROUP, "contoso.example")),
        &Value::Null,
        &[],
    );
    assert_eq!(again.status, 204, "{}", again.body);
    let emptied = arm.send("DELETE", &group_delete, &Value::Null, &[]);
    assert_eq!(emptied.status, 202, "{}", emptied.body);
}

// covers: dns RecordSets_Get
#[test]
fn a_new_zone_has_its_ns_and_soa_record_sets() {
    let arm = Arm::start();
    let zone = create_zone(&arm, GROUP, "contoso.example").json();
    let servers = zone["properties"]["nameServers"].clone();

    let ns = arm.send(
        "GET",
        &record_path("contoso.example", "NS", "%40"),
        &Value::Null,
        &[],
    );
    assert_eq!(ns.status, 200, "{}", ns.body);
    let ns = ns.json();
    assert_eq!(ns["name"], "@");
    assert_eq!(ns["properties"]["TTL"], 172_800);
    let nsdnames: Vec<Value> = ns["properties"]["NSRecords"]
        .as_array()
        .expect("NS records")
        .iter()
        .map(|record| record["nsdname"].clone())
        .collect();
    assert_eq!(Value::Array(nsdnames), servers);
    let soa = arm.send(
        "GET",
        &record_path("contoso.example", "SOA", "@"),
        &Value::Null,
        &[],
    );
    assert_eq!(soa.status, 200, "{}", soa.body);
    let soa = soa.json();
    assert_eq!(soa["properties"]["TTL"], 3600);
    assert_eq!(
        soa["properties"]["SOARecord"],
        json!({"host": servers[0], "email": "azuredns-hostmaster.microsoft.com",
            "serialNumber": 1, "refreshTime": 3600, "retryTime": 300, "expireTime": 2_419_200,
            "minimumTTL": 300})
    );
}

/// One record set of each type but SOA, which a caller can't create, with its name and its records.
fn sample_sets() -> [(&'static str, &'static str, Value); 9] {
    [
        (
            "A",
            "www",
            json!({"ARecords": [{"ipv4Address": "192.0.2.1"}, {"ipv4Address": "192.0.2.2"}]}),
        ),
        (
            "AAAA",
            "www",
            json!({"AAAARecords": [{"ipv6Address": "2001:db8::1"}, {"ipv6Address": "2001:db8::2"}]}),
        ),
        (
            "CAA",
            "@",
            json!({"caaRecords": [{"flags": 0, "tag": "issue", "value": "ca.contoso.example"},
            {"flags": 1, "tag": "issuewild", "value": "ca.contoso.example"}]}),
        ),
        (
            "CNAME",
            "alias",
            json!({"CNAMERecord": {"cname": "www.contoso.example"}}),
        ),
        (
            "MX",
            "@",
            json!({"MXRecords": [{"preference": 10, "exchange": "mail1.contoso.example"},
            {"preference": 20, "exchange": "mail2.contoso.example"}]}),
        ),
        (
            "NS",
            "child",
            json!({"NSRecords": [{"nsdname": "ns1.fabrikam.example."}, {"nsdname": "ns2.fabrikam.example."}]}),
        ),
        (
            "PTR",
            "1",
            json!({"PTRRecords": [{"ptrdname": "host1.contoso.example"}, {"ptrdname": "host2.contoso.example"}]}),
        ),
        (
            "SRV",
            "_sip._tcp",
            json!({"SRVRecords": [{"priority": 0, "weight": 5, "port": 5060, "target": "sip1.contoso.example"},
            {"priority": 10, "weight": 0, "port": 5061, "target": "sip2.contoso.example"}]}),
        ),
        (
            "TXT",
            "txt",
            json!({"TXTRecords": [{"value": ["first"]}, {"value": ["second"]}]}),
        ),
    ]
}

// covers: dns RecordSets_CreateOrUpdate
#[test]
fn record_sets_are_created_and_read() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    for (kind, name, records) in &sample_sets() {
        let mut properties = records.clone();
        properties["TTL"] = json!(3600);
        let created = arm.send(
            "PUT",
            &record_path("contoso.example", kind, name),
            &json!({"properties": properties}),
            &[],
        );
        assert_eq!(created.status, 201, "{kind} {name}: {}", created.body);
        let set = created.json();
        let fqdn = if *name == "@" {
            "contoso.example.".to_owned()
        } else {
            format!("{name}.contoso.example.")
        };
        assert_eq!(set["name"], *name);
        assert_eq!(set["properties"]["fqdn"], fqdn.as_str());
        assert_eq!(set["properties"]["TTL"], 3600);
        let field = records
            .as_object()
            .and_then(|fields| fields.keys().next())
            .expect("a field");
        assert_eq!(set["properties"][field], records[field], "{kind}");
        let read = arm.send(
            "GET",
            &record_path("contoso.example", kind, name),
            &Value::Null,
            &[],
        );
        assert_eq!(read.status, 200, "{}", read.body);
        assert_eq!(read.json(), set);
        assert_eq!(read.header("etag"), set["etag"].as_str());
    }
}

// covers: dns RecordSets_ListByType
// covers: dns RecordSets_ListByDnsZone
#[test]
fn record_sets_are_listed_by_zone_and_type() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    for (kind, name, mut properties) in sample_sets() {
        properties["TTL"] = json!(3600);
        create_record_set(&arm, kind, name, &properties);
    }

    let all = arm.send(
        "GET",
        &format!(
            "{}/recordsets?{VERSION}",
            zone_path(GROUP, "contoso.example")
        ),
        &Value::Null,
        &[],
    );
    assert_eq!(all.status, 200, "{}", all.body);
    let mut listed = names(&all);
    listed.sort();
    assert_eq!(
        listed,
        [
            "A www",
            "AAAA www",
            "CAA @",
            "CNAME alias",
            "MX @",
            "NS @",
            "NS child",
            "PTR 1",
            "SOA @",
            "SRV _sip._tcp",
            "TXT txt"
        ]
    );
    for (kind, expected) in [("TXT", vec!["TXT txt"]), ("NS", vec!["NS @", "NS child"])] {
        let by_type = arm.send(
            "GET",
            &format!("{}/{kind}?{VERSION}", zone_path(GROUP, "contoso.example")),
            &Value::Null,
            &[],
        );
        assert_eq!(by_type.status, 200, "{}", by_type.body);
        assert_eq!(names(&by_type), expected);
    }
    let counted = arm.send(
        "GET",
        &format!("{}?{VERSION}", zone_path(GROUP, "contoso.example")),
        &Value::Null,
        &[],
    );
    assert_eq!(counted.json()["properties"]["numberOfRecordSets"], 11);
}

/// The names on each page of the list at `path`, following every `nextLink`.
fn pages(arm: &Arm, path: &str) -> Vec<Vec<String>> {
    let mut pages = Vec::new();
    let mut next = Some(path.to_owned());
    while let Some(path) = next {
        assert!(pages.len() < 20, "the list at {path} doesn't end");
        let page = arm.send("GET", &path, &Value::Null, &[]);
        assert_eq!(page.status, 200, "{path}: {}", page.body);
        pages.push(names(&page));
        next = page.json()["nextLink"].as_str().map(|link| arm.local(link));
    }
    pages
}

// covers: dns RecordSets_ListAllByDnsZone
#[test]
fn record_sets_are_listed_in_pages() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    for (kind, name, mut properties) in sample_sets() {
        properties["TTL"] = json!(3600);
        create_record_set(&arm, kind, name, &properties);
    }
    let zone = zone_path(GROUP, "contoso.example");
    for list in ["all", "recordsets"] {
        assert_eq!(
            pages(&arm, &format!("{zone}/{list}?{VERSION}&%24top=3")),
            [
                vec!["A www", "AAAA www", "CAA @"],
                vec!["CNAME alias", "MX @", "NS @"],
                vec!["NS child", "PTR 1", "SOA @"],
                vec!["SRV _sip._tcp", "TXT txt"]
            ],
            "{list}"
        );
        // A page that holds every item left has no link.
        for top in ["", "&$top=11", "&$top=2147483647"] {
            let whole = pages(&arm, &format!("{zone}/{list}?{VERSION}{top}"));
            assert_eq!(whole.len(), 1, "{list} {top}");
            assert_eq!(whole[0].len(), 11, "{list} {top}");
        }
    }
    let missing = zone_path(GROUP, "fabrikam.example");
    let missing = arm.send(
        "GET",
        &format!("{missing}/all?{VERSION}&$top=1"),
        &Value::Null,
        &[],
    );
    assert_eq!(missing.status, 404, "{}", missing.body);
}

/// The suffix keeps the names that end with a dot and the suffix, in any letter case, and carries
/// to the next page with the page size. The name that equals the suffix isn't one of them.
#[test]
fn record_sets_are_listed_by_name_suffix() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let address = json!({"TTL": 60, "ARecords": [{"ipv4Address": "192.0.2.1"}]});
    for name in ["dev", "a.dev", "B.Dev", "c.dev", "webdev", "dev.web"] {
        create_record_set(&arm, "A", name, &address);
    }
    let text = json!({"TTL": 60, "TXTRecords": [{"value": ["text"]}]});
    create_record_set(&arm, "TXT", "d.dev", &text);
    let zone = zone_path(GROUP, "contoso.example");
    for list in ["all", "recordsets"] {
        assert_eq!(
            pages(
                &arm,
                &format!("{zone}/{list}?{VERSION}&$top=3&$recordsetnamesuffix=DEV")
            ),
            [vec!["A a.dev", "A B.Dev", "A c.dev"], vec!["TXT d.dev"]],
            "{list}"
        );
    }
    assert_eq!(
        pages(
            &arm,
            &format!("{zone}/A?{VERSION}&$top=2&$recordsetnamesuffix=dev")
        ),
        [vec!["A a.dev", "A B.Dev"], vec!["A c.dev"]]
    );
}

/// The next page starts after the last name of the page before it, so a delete of that name and a
/// create before it neither repeat nor skip another record set.
#[test]
fn a_write_between_pages_moves_no_other_record_set() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let address = json!({"TTL": 60, "ARecords": [{"ipv4Address": "192.0.2.1"}]});
    for name in ["b", "c", "d"] {
        create_record_set(&arm, "A", name, &address);
    }
    let list = format!("{}/A?{VERSION}&$top=2", zone_path(GROUP, "contoso.example"));
    let first = arm.send("GET", &list, &Value::Null, &[]);
    assert_eq!(names(&first), ["A b", "A c"]);
    let gone = record_path("contoso.example", "A", "c");
    assert_eq!(arm.send("DELETE", &gone, &Value::Null, &[]).status, 200);
    create_record_set(&arm, "A", "a", &address);
    let first = first.json();
    let next = first["nextLink"].as_str().expect("a link");
    assert_eq!(pages(&arm, &arm.local(next)), [["A d"]]);

    // A link replaces a cursor sent in another letter case, which the list reads too.
    let recased = next
        .replace("$skipToken", "%24SKIPTOKEN")
        .replace("$top=2", "$top=1");
    create_record_set(&arm, "A", "e", &address);
    assert_eq!(pages(&arm, &arm.local(&recased)), [["A d"], ["A e"]]);
}

#[test]
fn zones_are_listed_in_pages() {
    let arm = Arm::start();
    for (group, zone) in [
        (GROUP, "a.example"),
        (GROUP, "b.example"),
        (GROUP, "c.example"),
        (OTHER_GROUP, "a.example"),
    ] {
        assert_eq!(create_zone(&arm, group, zone).status, 201);
    }
    let [a, b, c] = ["a", "b", "c"].map(|name| format!("dnszones {name}.example"));
    let subscription = format!("/subscriptions/{SUBSCRIPTION}");
    let provider = "providers/Microsoft.Network/dnszones";
    assert_eq!(
        pages(&arm, &format!("{subscription}/{provider}?{VERSION}&$top=2")),
        [[a.clone(), b.clone()], [c.clone(), a.clone()]]
    );
    let group = format!("{subscription}/resourceGroups/{GROUP}/{provider}");
    assert_eq!(
        pages(&arm, &format!("{group}?{VERSION}&$top=2")),
        [vec![a, b], vec![c]]
    );
}

// covers: dns Zones_Update
#[test]
fn a_zone_update_replaces_the_tags_alone() {
    let arm = Arm::start();
    let created = create_zone(&arm, GROUP, "contoso.example").json();
    let address = json!({"TTL": 60, "ARecords": [{"ipv4Address": "192.0.2.1"}]});
    create_record_set(&arm, "A", "www", &address);
    let zone = format!("{}?{VERSION}", zone_path(GROUP, "contoso.example"));

    let tags = json!({"tags": {"owner": "dns"}});
    let updated = arm.send("PATCH", &zone, &tags, &[]);
    assert_eq!(updated.status, 200, "{}", updated.body);
    let etag = updated.header("etag").expect("an ETag").to_owned();
    assert_ne!(created["etag"], etag.as_str());
    let mut expected = created;
    expected["tags"] = json!({"owner": "dns"});
    expected["etag"] = json!(etag);
    expected["properties"]["numberOfRecordSets"] = json!(3);
    assert_eq!(updated.json(), expected);

    // A stale ETag and a body the provider doesn't take change nothing.
    let none = json!({"tags": {}});
    let stale = arm.send("PATCH", &zone, &none, &[("If-Match", "stale")]);
    assert_eq!(stale.status, 501, "{}", stale.body);
    for body in [
        json!({}),
        json!({"tags": null}),
        json!({"tags": {}, "location": "global"}),
    ] {
        let refused = arm.send("PATCH", &zone, &body, &[]);
        assert_eq!(refused.status, 501, "{body}: {}", refused.body);
    }
    let read = arm.send("GET", &zone, &Value::Null, &[]);
    assert_eq!(read.json(), expected);

    // A field other than the tags that is null counts as left out.
    let none = json!({"tags": {}, "location": null, "other": null});
    let cleared = arm.send("PATCH", &zone, &none, &[("If-Match", &etag)]);
    assert_eq!(cleared.status, 200, "{}", cleared.body);
    assert_eq!(cleared.json()["tags"], json!({}));

    let missing = format!("{}?{VERSION}", zone_path(GROUP, "fabrikam.example"));
    let missing = arm.send("PATCH", &missing, &tags, &[]);
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.json()["error"]["code"], "ResourceNotFound");
}

/// Creates a record set of `contoso.example`.
fn create_record_set(arm: &Arm, kind: &str, name: &str, properties: &Value) {
    let created = arm.send(
        "PUT",
        &record_path("contoso.example", kind, name),
        &json!({"properties": properties}),
        &[],
    );
    assert_eq!(created.status, 201, "{kind} {name}: {}", created.body);
}

// covers: dns RecordSets_Update
// covers: dns RecordSets_Delete
#[test]
fn a_record_set_is_updated_and_deleted_with_its_current_etag() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    create_record_set(
        &arm,
        "A",
        "www",
        &json!({"TTL": 3600, "ARecords": [{"ipv4Address": "192.0.2.1"}]}),
    );

    let www = record_path("contoso.example", "A", "www");
    let first = arm.send("GET", &www, &Value::Null, &[]).json();
    let first_etag = first["etag"].as_str().expect("an etag").to_owned();
    let quoted = format!("\"{first_etag}\"");
    let updated = arm.send(
        "PATCH",
        &www,
        &json!({"properties": {"TTL": 7200}}),
        &[("If-Match", &quoted)],
    );
    assert_eq!(updated.status, 200, "{}", updated.body);
    let updated = updated.json();
    assert_eq!(updated["properties"]["TTL"], 7200);
    assert_eq!(
        updated["properties"]["ARecords"],
        first["properties"]["ARecords"]
    );
    assert_ne!(updated["etag"], first_etag.as_str());
    assert_eq!(arm.send("GET", &www, &Value::Null, &[]).json(), updated);

    let current = format!("\"{}\"", updated["etag"].as_str().expect("an etag"));
    let removed = arm.send("DELETE", &www, &Value::Null, &[("If-Match", &current)]);
    assert_eq!(removed.status, 200, "{}", removed.body);
    let gone = arm.send("GET", &www, &Value::Null, &[]);
    assert_eq!(gone.status, 404, "{}", gone.body);
    assert_eq!(gone.json()["code"], "NotFound");
    assert_eq!(arm.send("DELETE", &www, &Value::Null, &[]).status, 204);
}

#[test]
fn a_create_with_if_none_match_succeeds_for_a_new_record_set() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let guarded = arm.send(
        "PUT",
        &record_path("contoso.example", "TXT", "guarded"),
        &json!({"properties": {"TTL": 3600, "TXTRecords": [{"value": ["one"]}]}}),
        &[("If-None-Match", "*")],
    );
    assert_eq!(guarded.status, 201, "{}", guarded.body);
}

/// The specification says `If-None-Match` values other than `*` are ignored, so a write with one
/// replaces an existing zone or record set.
#[test]
fn an_if_none_match_other_than_a_star_is_ignored() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    create_record_set(&arm, "A", "www", &json!({"TTL": 3600}));
    let zone = format!("{}?{VERSION}", zone_path(GROUP, "contoso.example"));
    let www = record_path("contoso.example", "A", "www");
    for (path, body) in [
        (&zone, json!({"location": "global"})),
        (&www, json!({"properties": {"TTL": 60}})),
    ] {
        let etag = arm.send("GET", path, &Value::Null, &[]).json()["etag"].clone();
        let quoted = format!("\"{}\"", etag.as_str().expect("an etag"));
        let replaced = arm.send("PUT", path, &body, &[("If-None-Match", &quoted)]);
        assert_eq!(replaced.status, 200, "{path}: {}", replaced.body);
        assert_ne!(replaced.json()["etag"], etag);
    }
}

/// A stale `If-Match`, or an `If-None-Match: *` for a resource that exists, gets Azure DNS's recorded
/// `412`.
#[test]
fn a_failed_condition_answers_412_and_changes_nothing() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    create_record_set(&arm, "A", "www", &json!({"TTL": 60, "ARecords": []}));
    let zone = format!("{}?{VERSION}", zone_path(GROUP, "contoso.example"));
    let www = record_path("contoso.example", "A", "www");
    let stale = ("If-Match", "\"00000000-0000-0000-0000-000000000000\"");
    let new = ("If-None-Match", "*");
    let zone_body = json!({"location": "global", "tags": {"env": "changed"}});
    let set_body = json!({"properties": {"TTL": 3600, "ARecords": []}});
    let modified = "has been modified (etag mismatch).";
    let exists = "exists already and hence cannot be created again.";
    for (path, method, condition, resource, problem) in [
        (&zone, "PUT", stale, "Zone contoso.example", modified),
        (&zone, "PUT", new, "Zone contoso.example", exists),
        (&zone, "DELETE", stale, "Zone contoso.example", modified),
        (&www, "PUT", stale, "Record set www", modified),
        (&www, "PUT", new, "Record set www", exists),
        (&www, "DELETE", stale, "Record set www", modified),
    ] {
        let before = arm.send("GET", path, &Value::Null, &[]).json();
        let body = match (method, resource) {
            ("DELETE", _) => &Value::Null,
            (_, "Record set www") => &set_body,
            _ => &zone_body,
        };
        let refused = arm.send(method, path, body, &[condition]);
        assert_eq!(refused.status, 412, "{method} {path}: {}", refused.body);
        let message = format!("The {resource} {problem}");
        let expected = json!({"code": "PreconditionFailed", "message": message});
        assert_eq!(refused.json(), expected, "{method} {path}");
        assert_eq!(arm.send("GET", path, &Value::Null, &[]).json(), before);
    }
}

/// No source gives Azure DNS's answer to a `PATCH` with a stale `If-Match`, so it gets Azure Double's
/// `501` and changes nothing.
#[test]
fn a_patch_with_a_stale_if_match_answers_501() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    create_record_set(&arm, "A", "www", &json!({"TTL": 60, "ARecords": []}));
    let www = record_path("contoso.example", "A", "www");
    let before = arm.send("GET", &www, &Value::Null, &[]).json();
    let stale = ("If-Match", "\"00000000-0000-0000-0000-000000000000\"");
    let body = json!({"properties": {"TTL": 3600}});
    let refused = arm.send("PATCH", &www, &body, &[stale]);
    assert_eq!(refused.status, 501, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "NotImplemented");
    assert_eq!(arm.send("GET", &www, &Value::Null, &[]).json(), before);
}

/// The specification defines `If-None-Match` only for the two creates, so a `PATCH` or delete with
/// `If-None-Match: *` gets Azure Double's `501` and changes nothing.
#[test]
fn an_if_none_match_star_outside_a_create_answers_501() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    create_record_set(&arm, "A", "www", &json!({"TTL": 60, "ARecords": []}));
    let zone = format!("{}?{VERSION}", zone_path(GROUP, "contoso.example"));
    let www = record_path("contoso.example", "A", "www");
    let body = json!({"properties": {"TTL": 3600}});
    for (path, method, body) in [
        (&www, "PATCH", &body),
        (&www, "DELETE", &Value::Null),
        (&zone, "DELETE", &Value::Null),
    ] {
        let before = arm.send("GET", path, &Value::Null, &[]).json();
        let refused = arm.send(method, path, body, &[("If-None-Match", "*")]);
        assert_eq!(refused.status, 501, "{method} {path}: {}", refused.body);
        assert_eq!(refused.json()["error"]["code"], "NotImplemented");
        assert_eq!(arm.send("GET", path, &Value::Null, &[]).json(), before);
    }
}

/// A zone that was never created gets Resource Manager's recorded `404`, unlike a deleted one.
#[test]
fn a_zone_that_never_existed_answers_resource_not_found() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let absent = format!("{}?{VERSION}", zone_path(GROUP, "absent.example"));
    let missing = arm.send("GET", &absent, &Value::Null, &[]);
    assert_eq!(missing.status, 404, "{}", missing.body);
    let message = format!(
        "The Resource 'Microsoft.Network/dnszones/absent.example' under resource group '{GROUP}' was not found."
    );
    let expected = json!({"error": {"code": "ResourceNotFound", "message": message}});
    assert_eq!(missing.json(), expected);
}

/// The cases whose Azure answer no source shows get Azure Double's `501` and change nothing: an
/// `If-Match` for a record set that doesn't exist, and a CNAME record set beside another record set
/// of its name, in either order.
#[test]
fn unpublished_refusals_answer_501_and_change_nothing() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let web = record_path("contoso.example", "A", "web");
    let created = arm.send(
        "PUT",
        &web,
        &json!({"properties": {"TTL": 3600, "ARecords": [{"ipv4Address": "192.0.2.10"}]}}),
        &[],
    );
    assert_eq!(created.status, 201, "{}", created.body);

    let absent = record_path("contoso.example", "A", "absent");
    let body = json!({"properties": {"TTL": 60, "ARecords": []}});
    for method in ["PUT", "PATCH", "DELETE"] {
        let refused = arm.send(method, &absent, &body, &[("If-Match", "*")]);
        assert_eq!(refused.status, 501, "{method}: {}", refused.body);
    }
    assert_eq!(arm.send("GET", &absent, &Value::Null, &[]).status, 404);

    let cname = arm.send(
        "PUT",
        &record_path("contoso.example", "CNAME", "web"),
        &json!({"properties": {"TTL": 3600, "CNAMERecord": {"cname": "www.contoso.example"}}}),
        &[],
    );
    assert_eq!(cname.status, 501, "{}", cname.body);
    let missing = arm.send(
        "GET",
        &record_path("contoso.example", "CNAME", "web"),
        &Value::Null,
        &[],
    );
    assert_eq!(missing.status, 404, "{}", missing.body);

    create_record_set(
        &arm,
        "CNAME",
        "alias",
        &json!({"TTL": 3600, "CNAMERecord": {"cname": "web.contoso.example"}}),
    );
    let beside = record_path("contoso.example", "A", "alias");
    let address = json!({"properties": {"TTL": 60, "ARecords": [{"ipv4Address": "192.0.2.1"}]}});
    let refused = arm.send("PUT", &beside, &address, &[]);
    assert_eq!(refused.status, 501, "{}", refused.body);
    assert_eq!(
        arm.send("GET", &beside, &Value::Null, &[]).status,
        404,
        "the refused A record set"
    );
}

/// The apex NS and SOA record sets of a zone can't be deleted on their own. The SOA record set's
/// delete gets Azure DNS's recorded `400`, and the NS record set's gets Azure Double's `501`. A zone
/// that doesn't exist has none, so their delete there gets the `404` any other record set's does.
#[test]
fn the_apex_ns_and_soa_record_sets_cant_be_deleted() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    for (kind, status) in [("NS", 501), ("SOA", 400)] {
        let apex = record_path("contoso.example", kind, "@");
        let refused = arm.send("DELETE", &apex, &Value::Null, &[]);
        assert_eq!(refused.status, status, "{}", refused.body);
        if kind == "SOA" {
            let message = "RecordSets of type 'SOA' with name '@' cannot be deleted.";
            let expected = json!({"code": "BadRequest", "message": message});
            assert_eq!(refused.json(), expected);
        }
        assert_eq!(arm.send("GET", &apex, &Value::Null, &[]).status, 200);
        let absent = record_path("absent.example", kind, "@");
        assert_eq!(arm.send("DELETE", &absent, &Value::Null, &[]).status, 404);
    }
}

/// Reads the record set of `contoso.example` at `path`, and returns its document.
fn read_set(arm: &Arm, path: &str) -> Value {
    let read = arm.send("GET", path, &Value::Null, &[]);
    assert_eq!(read.status, 200, "{}", read.body);
    read.json()
}

/// The zone's own NS record set takes a new TTL, metadata and more name servers, and keeps the ones
/// the zone was given. A write without one of those, by `PUT` or `PATCH`, changes nothing.
// covers: dns RecordSets_CreateOrUpdate
// covers: dns RecordSets_Update
#[test]
fn the_apex_ns_record_set_keeps_its_name_servers() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let apex = record_path("contoso.example", "NS", "@");
    let first = read_set(&arm, &apex);
    let assigned = first["properties"]["NSRecords"].clone();
    let etag = format!("\"{}\"", first["etag"].as_str().expect("an etag"));
    let mut servers = assigned.as_array().expect("the name servers").clone();
    servers.push(json!({"nsdname": "ns1.fabrikam.example."}));
    let put = arm.send(
        "PUT",
        &apex,
        &json!({"properties": {"TTL": 3600, "metadata": {"env": "test"}, "NSRecords": servers}}),
        &[("If-Match", &etag)],
    );
    assert_eq!(put.status, 200, "{}", put.body);
    let changed = put.json();
    assert_eq!(changed["properties"]["TTL"], 3600);
    assert_eq!(changed["properties"]["metadata"], json!({"env": "test"}));
    assert_eq!(changed["properties"]["NSRecords"], json!(servers));
    assert_ne!(changed["etag"], first["etag"]);
    assert_eq!(read_set(&arm, &apex), changed);

    for (method, records) in [
        ("PUT", json!(servers[1..])),
        ("PUT", json!([])),
        ("PATCH", json!([{"nsdname": "ns1.fabrikam.example."}])),
    ] {
        let body = json!({"properties": {"TTL": 60, "NSRecords": records}});
        let refused = arm.send(method, &apex, &body, &[]);
        assert_eq!(refused.status, 501, "{method} {body}: {}", refused.body);
        assert_eq!(read_set(&arm, &apex), changed);
    }
    let without = json!({"properties": {"TTL": 60}});
    assert_eq!(arm.send("PUT", &apex, &without, &[]).status, 501);

    let patched = arm.send(
        "PATCH",
        &apex,
        &json!({"properties": {"NSRecords": assigned}}),
        &[],
    );
    assert_eq!(patched.status, 200, "{}", patched.body);
    assert_eq!(patched.json()["properties"]["NSRecords"], assigned);
    assert_eq!(patched.json()["properties"]["TTL"], 3600);
}

/// The zone's SOA record takes a new value for every field but its host. A write of another host, or
/// one that leaves out a field or has a dot in the email's mailbox name, changes nothing.
// covers: dns RecordSets_CreateOrUpdate
// covers: dns RecordSets_Update
#[test]
fn the_soa_record_changes_and_keeps_its_host() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let apex = record_path("contoso.example", "SOA", "@");
    let first = read_set(&arm, &apex);
    let etag = format!("\"{}\"", first["etag"].as_str().expect("an etag"));
    let record = json!({"host": first["properties"]["SOARecord"]["host"],
        "email": "admin@contoso.example", "serialNumber": 7, "refreshTime": 13, "retryTime": 666,
        "expireTime": 42, "minimumTTL": 321});
    let put = arm.send(
        "PUT",
        &apex,
        &json!({"properties": {"TTL": 110_901, "SOARecord": record}}),
        &[("If-Match", &etag)],
    );
    assert_eq!(put.status, 200, "{}", put.body);
    let changed = put.json();
    assert_eq!(changed["properties"]["TTL"], 110_901);
    assert_eq!(changed["properties"]["SOARecord"], record);
    assert_ne!(changed["etag"], first["etag"]);
    assert_eq!(read_set(&arm, &apex), changed);

    let mut other_host = record.clone();
    other_host["host"] = json!("ns1.fabrikam.example.");
    let mut dotted = record.clone();
    dotted["email"] = json!("john.smith@contoso.example");
    let mut escaped = record.clone();
    escaped["email"] = json!("john\\.smith.contoso.example");
    let mut partial = record.clone();
    partial["email"] = Value::Null;
    for (method, body) in [
        ("PUT", json!({"TTL": 60, "SOARecord": other_host})),
        ("PATCH", json!({"SOARecord": other_host})),
        ("PUT", json!({"TTL": 60, "SOARecord": dotted})),
        ("PATCH", json!({"SOARecord": escaped})),
        ("PUT", json!({"TTL": 60, "SOARecord": partial})),
        ("PUT", json!({"TTL": 60})),
    ] {
        let refused = arm.send(method, &apex, &json!({"properties": body}), &[]);
        assert_eq!(refused.status, 501, "{method} {body}: {}", refused.body);
        assert_eq!(read_set(&arm, &apex), changed);
    }

    let patched = arm.send(
        "PATCH",
        &apex,
        &json!({"properties": {"metadata": {"env": "test"}}}),
        &[],
    );
    assert_eq!(patched.status, 200, "{}", patched.body);
    assert_eq!(patched.json()["properties"]["SOARecord"], record);
    let mut without_at = record.clone();
    without_at["email"] = json!("admin.contoso.example");
    let patch = json!({"properties": {"SOARecord": without_at}});
    let patched = arm.send("PATCH", &apex, &patch, &[]);
    assert_eq!(patched.status, 200, "{}", patched.body);
    assert_eq!(patched.json()["properties"]["SOARecord"], without_at);
    assert_eq!(patched.json()["properties"]["metadata"]["env"], "test");

    let named = record_path("contoso.example", "SOA", "www");
    let body = json!({"properties": {"TTL": 60, "SOARecord": record}});
    let refused = arm.send("PUT", &named, &body, &[]);
    assert_eq!(refused.status, 501, "{}", refused.body);
    assert_eq!(arm.send("GET", &named, &Value::Null, &[]).status, 404);
}

/// The properties of an alias of the record set `name` of type `kind` in `contoso.example`.
fn alias_of(kind: &str, name: &str) -> Value {
    let zone = zone_path(GROUP, "contoso.example");
    json!({"targetResource": {"id": format!("{zone}/{kind}/{name}")}})
}

/// An alias of each type that can be one takes its target's TTL, now and when that changes, and has
/// no records. Once its target is gone, it keeps its `ETag` and TTL and references nothing.
// covers: dns RecordSets_CreateOrUpdate
// covers: dns RecordSets_Delete
#[test]
fn an_alias_follows_its_target_until_the_target_is_deleted() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    for (kind, field, records) in [
        ("A", "ARecords", json!([{"ipv4Address": "192.0.2.1"}])),
        (
            "AAAA",
            "AAAARecords",
            json!([{"ipv6Address": "2001:db8::1"}]),
        ),
        ("CNAME", "CNAMERecord", json!({"cname": "www.example"})),
    ] {
        let (name, other) = (format!("{kind}-target"), format!("{kind}-alias"));
        let properties = json!({"TTL": 100, field: records});
        create_record_set(&arm, kind, &name, &properties);
        let target = record_path("contoso.example", kind, &name);
        let ordinary = read_set(&arm, &target);
        assert_eq!(ordinary["properties"]["targetResource"], json!({}));

        let alias = record_path("contoso.example", kind, &other);
        let mut sent = alias_of(kind, &name);
        sent["TTL"] = json!(3600);
        create_record_set(&arm, kind, &other, &sent);
        let created = read_set(&arm, &alias);
        assert_eq!(created["properties"]["TTL"], 100);
        assert_eq!(
            created["properties"]["targetResource"],
            sent["targetResource"]
        );
        assert_eq!(created["properties"].get(field), None);

        let patched = arm.send("PATCH", &target, &json!({"properties": {"TTL": 200}}), &[]);
        assert_eq!(patched.status, 200, "{}", patched.body);
        let mut followed = created.clone();
        followed["properties"]["TTL"] = json!(200);
        assert_eq!(read_set(&arm, &alias), followed);

        let deleted = arm.send("DELETE", &target, &Value::Null, &[]);
        assert_eq!(deleted.status, 200, "{}", deleted.body);
        followed["properties"]["targetResource"] = json!({});
        if kind != "CNAME" {
            followed["properties"][field] = json!([]);
        }
        assert_eq!(read_set(&arm, &alias), followed);
        create_record_set(&arm, kind, &name, &properties);
        assert_eq!(read_set(&arm, &alias), followed);
    }
}

/// A `PUT` makes a record set an alias and an alias a record set again. A `PATCH` changes an alias's
/// metadata, also when it repeats the alias's TTL and target.
// covers: dns RecordSets_CreateOrUpdate
// covers: dns RecordSets_Update
#[test]
fn a_record_set_becomes_an_alias_and_back() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let address = json!({"TTL": 100, "ARecords": [{"ipv4Address": "192.0.2.1"}]});
    create_record_set(&arm, "A", "www", &address);
    create_record_set(&arm, "A", "@", &address);
    let apex = record_path("contoso.example", "A", "@");
    let alias = alias_of("A", "www");
    let put = arm.send("PUT", &apex, &json!({"properties": alias}), &[]);
    assert_eq!(put.status, 200, "{}", put.body);
    assert_eq!(put.json()["properties"].get("ARecords"), None);

    let mut same = alias.clone();
    same["TTL"] = json!(100);
    same["metadata"] = json!({"env": "test"});
    let patched = arm.send("PATCH", &apex, &json!({"properties": same}), &[]);
    assert_eq!(patched.status, 200, "{}", patched.body);
    let changed = patched.json();
    assert_eq!(changed["properties"]["metadata"], json!({"env": "test"}));
    assert_eq!(
        changed["properties"]["targetResource"],
        alias["targetResource"]
    );
    assert_ne!(changed["etag"], put.json()["etag"]);

    let cleared = arm.send("PUT", &apex, &json!({"properties": {"TTL": 60}}), &[]);
    assert_eq!(cleared.status, 200, "{}", cleared.body);
    assert_eq!(cleared.json()["properties"]["TTL"], 60);
    assert_eq!(cleared.json()["properties"]["ARecords"], json!([]));
    assert_eq!(cleared.json()["properties"]["targetResource"], json!({}));
    let target = record_path("contoso.example", "A", "www");
    let moved = arm.send("PATCH", &target, &json!({"properties": {"TTL": 5}}), &[]);
    assert_eq!(moved.status, 200, "{}", moved.body);
    assert_eq!(read_set(&arm, &apex), cleared.json());
}

/// A `PUT` that makes a CNAME alias an ordinary record set needs a `CNAMERecord`, whose `cname` can
/// be empty. One without it gets Azure Double's `501` and changes nothing.
#[test]
fn a_cname_alias_is_cleared_with_an_empty_cname() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let record = json!({"TTL": 100, "CNAMERecord": {"cname": "a.example"}});
    create_record_set(&arm, "CNAME", "www", &record);
    create_record_set(&arm, "CNAME", "alias", &alias_of("CNAME", "www"));
    let alias = record_path("contoso.example", "CNAME", "alias");
    let before = read_set(&arm, &alias);

    let refused = arm.send("PUT", &alias, &json!({"properties": {"TTL": 60}}), &[]);
    assert_eq!(refused.status, 501, "{}", refused.body);
    assert_eq!(read_set(&arm, &alias), before);

    let empty = json!({"properties": {"TTL": 60, "CNAMERecord": {"cname": ""}}});
    let cleared = arm.send("PUT", &alias, &empty, &[]);
    assert_eq!(cleared.status, 200, "{}", cleared.body);
    let set = cleared.json();
    assert_eq!(set["properties"]["TTL"], 60);
    assert_eq!(set["properties"]["targetResource"], json!({}));
    assert_eq!(set["properties"].get("CNAMERecord"), None);
}

/// The aliases the provider doesn't serve get Azure Double's `501` and change nothing.
#[test]
fn other_aliases_answer_501_and_change_nothing() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    create_zone(&arm, GROUP, "other.example");
    let address = json!([{"ipv4Address": "192.0.2.1"}]);
    let ordinary = json!({"TTL": 100, "ARecords": address});
    create_record_set(&arm, "A", "www", &ordinary);
    create_record_set(&arm, "A", "other", &ordinary);
    create_record_set(&arm, "A", "alias", &alias_of("A", "www"));
    create_record_set(&arm, "MX", "mail", &json!({"TTL": 100}));
    let outside = zone_path(GROUP, "other.example");
    let mut full = alias_of("A", "www");
    full["ARecords"] = address.clone();
    for (method, kind, name, properties) in [
        ("PUT", "A", "new", alias_of("A", "absent")),
        ("PUT", "A", "new", alias_of("A", "alias")),
        ("PUT", "A", "www", alias_of("A", "www")),
        ("PUT", "A", "www", alias_of("A", "alias")),
        ("PUT", "A", "www", alias_of("A", "other")),
        ("PUT", "AAAA", "new", alias_of("A", "www")),
        ("PUT", "MX", "new", alias_of("MX", "mail")),
        (
            "PUT",
            "A",
            "new",
            json!({"targetResource": {"id": format!("{outside}/A/www")}}),
        ),
        (
            "PUT",
            "A",
            "new",
            json!({"targetResource": {"id": "/subscriptions/x/resourceGroups/y/providers/Microsoft.Network/publicIPAddresses/z"}}),
        ),
        ("PUT", "A", "new", full),
        ("PATCH", "A", "www", alias_of("A", "alias")),
        ("PATCH", "A", "alias", alias_of("A", "absent")),
        ("PATCH", "A", "alias", json!({"targetResource": {}})),
        ("PATCH", "A", "alias", json!({"TTL": 60})),
        ("PATCH", "A", "alias", json!({"ARecords": address})),
    ] {
        let path = record_path("contoso.example", kind, name);
        let before = arm.send("GET", &path, &Value::Null, &[]);
        let refused = arm.send(method, &path, &json!({"properties": properties}), &[]);
        assert_eq!(refused.status, 501, "{method} {properties}");
        assert_eq!(refused.json()["error"]["code"], "NotImplemented");
        let after = arm.send("GET", &path, &Value::Null, &[]);
        assert_eq!((after.status, after.body), (before.status, before.body));
    }
}

/// One record set takes 50 aliases, and replacing one of them adds none.
#[test]
fn a_record_set_takes_50_aliases() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let address = json!({"TTL": 100, "ARecords": [{"ipv4Address": "192.0.2.1"}]});
    create_record_set(&arm, "A", "www", &address);
    let alias = alias_of("A", "www");
    for number in 0..50 {
        create_record_set(&arm, "A", &format!("alias{number}"), &alias);
    }
    let body = json!({"properties": alias});
    let put = |name| {
        arm.send(
            "PUT",
            &record_path("contoso.example", "A", name),
            &body,
            &[],
        )
    };
    assert_eq!(put("one-more").status, 501);
    assert_eq!(put("alias0").status, 200);
}

/// A CNAME record set whose `cname` is empty has no record, by `PUT` and by `PATCH`.
// covers: dns RecordSets_CreateOrUpdate
// covers: dns RecordSets_Update
#[test]
fn a_cname_record_set_can_be_empty() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let empty = json!({"TTL": 60, "CNAMERecord": {"cname": ""}});
    create_record_set(&arm, "CNAME", "www", &empty);
    let path = record_path("contoso.example", "CNAME", "www");
    assert_eq!(read_set(&arm, &path)["properties"].get("CNAMERecord"), None);
    for (name, record) in [
        ("a.example", Some(json!({"cname": "a.example"}))),
        ("", None),
    ] {
        let body = json!({"properties": {"CNAMERecord": {"cname": name}}});
        let patched = arm.send("PATCH", &path, &body, &[]);
        assert_eq!(patched.status, 200, "{}", patched.body);
        let set = patched.json();
        assert_eq!(set["properties"].get("CNAMERecord"), record.as_ref());
    }
}

/// The aliases of each resource a request names come back in the request's order, from every zone of
/// the subscription, with an ID compared in any letter case. A resource without one has none.
// covers: dns DnsResourceReference_GetByTargetResources
#[test]
fn the_aliases_of_a_resource_are_listed() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let address = json!({"TTL": 100, "ARecords": [{"ipv4Address": "192.0.2.1"}]});
    create_record_set(&arm, "A", "www", &address);
    create_record_set(&arm, "A", "two", &alias_of("A", "www"));
    create_record_set(&arm, "A", "one", &alias_of("A", "www"));
    let path = format!(
        "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Network/getDnsResourceReference?{VERSION}"
    );
    let target = alias_of("A", "www")["targetResource"].clone();
    let upper = json!({"id": target["id"].as_str().expect("an ID").to_uppercase()});
    let absent = json!({"id": "/subscriptions/x"});
    let ask = |targets: &Value| {
        let body = json!({"properties": {"targetResources": targets}});
        let listed = arm.send("POST", &path, &body, &[]);
        assert_eq!(listed.status, 200, "{}", listed.body);
        listed.json()
    };
    let id = |name| read_set(&arm, &record_path("contoso.example", "A", name))["id"].clone();
    let sets = json!([{"id": id("one")}, {"id": id("two")}]);
    assert_eq!(
        ask(&json!([absent, target, upper])),
        json!({"properties": {"dnsResourceReferences": [
            {"dnsResources": [], "targetResource": absent},
            {"dnsResources": sets, "targetResource": target},
            {"dnsResources": sets, "targetResource": upper},
        ]}})
    );
    let www = record_path("contoso.example", "A", "www");
    assert_eq!(arm.send("DELETE", &www, &Value::Null, &[]).status, 200);
    assert_eq!(
        ask(&json!([target]))["properties"]["dnsResourceReferences"][0]["dnsResources"],
        json!([])
    );
    for body in [
        json!({}),
        json!({"properties": {"targetResources": "x"}}),
        json!({"properties": {"targetResources": [{}]}}),
        json!({"properties": {"targetResources": [{"id": ""}]}}),
        json!({"properties": {"targetResources": [target, {"id": "/x", "name": "y"}]}}),
        json!({"properties": {"targetResources": [target], "filter": "x"}}),
        json!({"properties": {"targetResources": [target]}, "filter": "x"}),
    ] {
        let refused = arm.send("POST", &path, &body, &[]);
        assert_eq!(refused.status, 501, "{}", refused.body);
    }
}

/// A body with a field of the wrong type, or without a required one, gets Azure Double's `501` and
/// changes nothing.
#[test]
fn malformed_bodies_answer_501_and_change_nothing() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let other = format!("{}?{VERSION}", zone_path(GROUP, "other.example"));
    let www = record_path("contoso.example", "A", "www");
    let alias = record_path("contoso.example", "CNAME", "alias");
    let ptr = record_path("contoso.example", "PTR", "1");
    for (path, body) in [
        (&other, json!({})),
        (&other, json!({"location": 5})),
        (
            &other,
            json!({"location": "global", "properties": {"zoneType": 5}}),
        ),
        (&www, json!({"properties": {"ARecords": []}})),
        (&www, json!({"properties": {"TTL": "60"}})),
        (&alias, json!({"properties": {"TTL": 60}})),
        (
            &ptr,
            json!({"properties": {"TTL": 60, "PTRRecords": [{"ptrdname": ""}]}}),
        ),
    ] {
        let answer = arm.send("PUT", path, &body, &[]);
        assert_eq!(answer.status, 501, "{path} {body}: {}", answer.body);
        assert_eq!(answer.json()["error"]["code"], "NotImplemented");
        assert_eq!(arm.send("GET", path, &Value::Null, &[]).status, 404);
    }
}

/// Requests the provider would otherwise serve only in part, or that fall outside Microsoft Learn's
/// limits, get Azure Double's `501` and change nothing.
#[test]
fn partly_served_requests_and_names_outside_the_limits_answer_501() {
    let arm = Arm::start();
    create_zone(&arm, GROUP, "contoso.example");
    let refused = create_zone(&arm, GROUP, "single-label");
    assert_eq!(refused.status, 501, "{}", refused.body);

    let www = record_path("contoso.example", "A", "www");
    let address = json!([{"ipv4Address": "192.0.2.1"}]);
    for (path, body) in [
        (
            www.clone(),
            json!({"properties": {"TTL": 0, "ARecords": address}}),
        ),
        (
            www.clone(),
            json!({"properties": {"TTL": -1, "ARecords": address}}),
        ),
        (
            record_path("contoso.example", "MX", "www"),
            json!({"properties": {"TTL": 60,
                "MXRecords": [{"preference": 70_000, "exchange": "mail.contoso.example"}]}}),
        ),
        (
            record_path("contoso.example", "SRV", "_sip._tcp"),
            json!({"properties": {"TTL": 60, "SRVRecords": [
                {"priority": 1, "weight": 1, "port": 65_536, "target": "sip.contoso.example"}]}}),
        ),
        (
            record_path("contoso.example", "CAA", "www"),
            json!({"properties": {"TTL": 60,
                "caaRecords": [{"flags": 256, "tag": "issue", "value": "ca.contoso.example"}]}}),
        ),
        (
            record_path("contoso.example", "CAA", "www"),
            json!({"properties": {"TTL": 60,
                "caaRecords": [{"flags": 0, "tag": "other", "value": "ca.contoso.example"}]}}),
        ),
        (
            record_path("contoso.example", "NS", "*"),
            json!({"properties": {"TTL": 60, "NSRecords": [{"nsdname": "ns1.fabrikam.example."}]}}),
        ),
        (
            www.clone(),
            json!({"properties": {"TTL": 60, "ARecords": address}, "tags": {}}),
        ),
        (
            www.clone(),
            json!({"properties": {"TTL": 60, "ARecords": vec![address[0].clone(); 21]}}),
        ),
        (
            format!("{www}&$expand=x"),
            json!({"properties": {"TTL": 60, "ARecords": address}}),
        ),
        (
            record_path("contoso.example", "A", "foo.*"),
            json!({"properties": {"TTL": 60, "ARecords": address}}),
        ),
    ] {
        let answer = arm.send("PUT", &path, &body, &[]);
        assert_eq!(answer.status, 501, "{path} {body}: {}", answer.body);
        assert_eq!(answer.json()["error"]["code"], "NotImplemented");
    }
    let list = format!(
        "{}/recordsets?{VERSION}",
        zone_path(GROUP, "contoso.example")
    );
    assert_eq!(names(&arm.send("GET", &list, &Value::Null, &[])).len(), 2);
    for query in [
        "$top=0",
        "$recordsetnamesuffix=",
        "$skipToken=other",
        "$skipToken=7a7a",
    ] {
        let refused = arm.send("GET", &format!("{list}&{query}"), &Value::Null, &[]);
        assert_eq!(refused.status, 501, "{query}: {}", refused.body);
    }
    let zones = format!("{}?{VERSION}", zone_path(GROUP, ""));
    let zones = zones.replace("/?", "?");
    assert_eq!(arm.send("GET", &zones, &Value::Null, &[]).status, 200);
    for query in ["$recordsetnamesuffix=example", "$skipToken=7a7a"] {
        let refused = arm.send("GET", &format!("{zones}&{query}"), &Value::Null, &[]);
        assert_eq!(refused.status, 501, "{query}: {}", refused.body);
    }

    let wildcard = arm.send(
        "PUT",
        &record_path("contoso.example", "A", "*"),
        &json!({"properties": {"TTL": 60, "ARecords": address}}),
        &[],
    );
    assert_eq!(wildcard.status, 201, "{}", wildcard.body);
}

/// A subscription holds 250 public zones, Azure's default quota, across its resource groups. An
/// existing zone can still be replaced, and a delete makes room.
#[test]
fn a_subscription_holds_250_zones() {
    let arm = Arm::start();
    for number in 0..250 {
        let group = if number % 2 == 0 { GROUP } else { OTHER_GROUP };
        let created = create_zone(&arm, group, &format!("zone{number}.example"));
        assert_eq!(created.status, 201, "{}", created.body);
    }
    let list = format!("/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Network/dnszones");
    let pages = pages(&arm, &format!("{list}?{VERSION}"));
    assert_eq!(
        pages.iter().map(Vec::len).collect::<Vec<_>>(),
        [100, 100, 50]
    );
    let refused = create_zone(&arm, GROUP, "one-more.example");
    assert_eq!(refused.status, 501, "{}", refused.body);
    assert_eq!(create_zone(&arm, GROUP, "zone0.example").status, 200);
    let zone = format!("{}?{VERSION}", zone_path(GROUP, "zone0.example"));
    assert_eq!(arm.send("DELETE", &zone, &Value::Null, &[]).status, 202);
    assert_eq!(create_zone(&arm, GROUP, "one-more.example").status, 201);
}

/// Resource Manager's checks run before the provider: a missing api-version gets the published
/// `400 MissingApiVersionParameter`, another version Azure Double's `501`, and a request without a
/// token `401`. None of them creates a zone.
#[test]
fn requests_pass_resource_managers_checks_first() {
    let arm = Arm::start();
    let path = zone_path(GROUP, "contoso.example");
    let body = json!({"location": "global"});
    let missing = arm.send("PUT", &path, &body, &[]);
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_eq!(
        missing.json()["error"]["code"],
        "MissingApiVersionParameter"
    );
    let other = arm.send(
        "PUT",
        &format!("{path}?api-version=2023-07-01-preview"),
        &body,
        &[],
    );
    assert_eq!(other.status, 501, "{}", other.body);
    let anonymous = send(
        arm.server.endpoint("resourceManager"),
        "PUT",
        &format!("{path}?{VERSION}"),
        &body.to_string(),
        &[("Content-Type", "application/json")],
    );
    assert_eq!(anonymous.status, 401, "{}", anonymous.body);
    let read = arm.send("GET", &format!("{path}?{VERSION}"), &Value::Null, &[]);
    assert_eq!(read.status, 404, "{}", read.body);
}
