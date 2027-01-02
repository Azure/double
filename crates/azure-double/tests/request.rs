//! Runs `azure-double start` and reads its request log the way a person diagnosing a failing client
//! does: every listener records each request it answers, and `azure-double request list` or
//! `GET /api/management/requests` shows the newest entries. `start --request-log <path>` also
//! appends each entry to a file as one line of JSON.

#[cfg(unix)]
use crate::support::child::{Child, HANG_LIMIT};
use crate::support::instance;
#[cfg(unix)]
use crate::support::pipe::Pipe;
use crate::support::tls_client::StateHome;
use crate::support::unseeded;
use std::collections::BTreeSet;
use std::env;
use std::fs;
#[cfg(unix)]
use std::fs::OpenOptions;
#[cfg(unix)]
use std::io::{BufRead as _, BufReader, Write as _};
#[cfg(unix)]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::UNIX_EPOCH;

use azure_double_ambient::SystemClock;

use serde_json::{Value, json};

use instance::{Instance, send, stderr};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// The number of entries the log keeps, as `docs/management.md` documents it.
const RING_SIZE: usize = 1000;
/// A path that no Azure service API defines, so no provider route serves it on any listener.
const UNROUTED: &str = "/azure-double-test/unrouted";
/// The fields every entry has, and no others.
const FIELDS: [&str; 8] = [
    "time",
    "host",
    "method",
    "path",
    "query",
    "status",
    "durationMs",
    "answeredBy",
];

#[test]
fn host_help_and_management_choices_match_the_listeners_and_optional_filters_work() {
    let server = Instance::start(
        BIN,
        &[
            "--devops-port",
            "0",
            "--blob-port",
            "0",
            "--queue-port",
            "0",
            "--table-port",
            "0",
            "--app-configuration-port",
            "0",
            "--communication-email-port",
            "0",
            "--managed-identity-origin",
            "http://127.0.0.1:0",
        ],
    );
    let names: BTreeSet<_> = server.ready["endpoints"]
        .as_object()
        .expect("endpoints")
        .keys()
        .map(String::as_str)
        .collect();
    let filtered_hosts = ["devOps", "managedIdentity", "table"];
    for host in filtered_hosts {
        assert!(names.contains(host), "{host} missing from {names:?}");
    }
    let listing = server.send("portal", "GET", "/api/management", &[]).json();
    for args in [["request", "list"], ["fault", "set"]] {
        let output = server.run(&[args[0], args[1], "--help"]);
        assert!(output.status.success(), "{}", stderr(&output));
        let help = String::from_utf8_lossy(&output.stdout);
        for name in &names {
            assert!(help.contains(name), "{name} missing from {help}");
        }
        let command = format!("azure-double {} {}", args[0], args[1]);
        let operation = listing["operations"]
            .as_array()
            .expect("operations")
            .iter()
            .find(|operation| operation["command"] == command)
            .expect("operation");
        let choices = operation["input"]
            .as_array()
            .expect("inputs")
            .iter()
            .find(|input| input["name"] == "host")
            .expect("host input")["choices"]
            .as_array()
            .expect("listener choices");
        assert_eq!(choices.len(), names.len());
        assert_eq!(
            choices
                .iter()
                .map(|choice| choice["value"].as_str().expect("listener name"))
                .collect::<BTreeSet<_>>(),
            names
        );
        for (host, label) in [
            ("blob", "Azure Blob Storage"),
            ("table", "Azure Table Storage"),
        ] {
            let choice = choices
                .iter()
                .find(|choice| choice["value"] == host)
                .expect("storage listener choice");
            assert_eq!(choice["label"], label, "{choice}");
        }
    }

    for host in filtered_hosts {
        server.send(host, "GET", UNROUTED, &[]);
    }
    for host in filtered_hosts {
        let output = server.run(&["request", "list", "--host", host, "--output", "json"]);
        assert!(output.status.success(), "{}", stderr(&output));
        let entries: Vec<Value> = serde_json::from_slice(&output.stdout).expect("entries");
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0]["host"], host);
        assert_eq!(entries[0]["path"], UNROUTED);
    }
}

#[test]
fn cloud_discovery_reports_the_running_listeners_and_records_the_request() {
    let server = Instance::start(BIN, &[]);
    let path = "/metadata/endpoints?api-version=2022-09-01";
    let answer = server.send("resourceManager", "GET", path, &[]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let cloud = answer.json();
    assert_eq!(cloud["name"], "AzureDouble");
    assert_eq!(cloud["resourceManager"], server.endpoint("resourceManager"));
    assert_eq!(
        cloud["authentication"]["loginEndpoint"],
        server.endpoint("authority")
    );
    assert_eq!(cloud["microsoftGraphResourceId"], server.endpoint("graph"));
    assert_eq!(
        cloud["authentication"]["audiences"],
        json!([
            "https://management.core.windows.net/",
            "https://management.azure.com/"
        ])
    );
    // The default Key Vault origin is an address, not a wildcard that serves vaults by name.
    assert_eq!(cloud["suffixes"], json!({}));
    let entries = list(&server, "?host=resourceManager");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["answeredBy"], "route:metadata");
    assert_eq!(entries[0]["query"], "api-version=2022-09-01");
    assert_eq!(
        server.send("resourceManager", "POST", path, &[]).status,
        405
    );
    assert_eq!(server.send("graph", "GET", path, &[]).status, 501);
}

/// The entry gives the ID of the sign-in route, so a script finds token requests by `route:token`.
#[test]
fn a_sign_in_request_is_recorded_with_the_id_of_its_route() {
    let server = Instance::start(BIN, &[]);
    for (method, path) in [
        ("POST", "/common/oauth2/v2.0/token"),
        ("GET", "/common/.well-known/openid-configuration"),
        ("GET", "/common/discovery/v2.0/keys"),
        ("GET", "/common/discovery/keys"),
    ] {
        server.send("authority", method, path, &[]);
    }
    let entries = list(&server, "?host=authority");
    let answered: Vec<&Value> = entries.iter().map(|entry| &entry["answeredBy"]).collect();
    assert_eq!(
        answered,
        [
            "route:token",
            "route:discovery-v1",
            "route:keys",
            "route:keys-v1"
        ]
    );
}

/// An update of a named version has its own route ID, so a script tells it apart from an update of
/// the newest version.
#[test]
fn a_secret_update_is_recorded_with_the_id_of_its_route() {
    let server = Instance::start(BIN, &[]);
    for path in ["/secrets/s1/", "/secrets/s1/0123"] {
        server.send("keyVault", "PATCH", path, &[]);
    }
    let entries = list(&server, "?host=keyVault");
    let answered: Vec<&Value> = entries.iter().map(|entry| &entry["answeredBy"]).collect();
    assert_eq!(
        answered,
        ["route:update-secret", "route:update-secret-version"]
    );
}

/// The list that `ARM_CLOUD_METADATA_URL` makes the Azure CLI read holds the cloud twice: as the
/// single object names it, and as `AzureStack`.
#[test]
fn cloud_discovery_lists_the_cloud_under_its_name_and_as_azure_stack() {
    let server = Instance::start(BIN, &[]);
    let read = |version: &str| {
        let path = format!("/metadata/endpoints?api-version={version}");
        let answer = server.send("resourceManager", "GET", &path, &[]);
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()
    };
    let single = read("2022-09-01");
    assert_eq!(single["name"], "AzureDouble");
    let mut stack = single.clone();
    stack["name"] = json!("AzureStack");
    assert_eq!(read("2019-05-01"), json!([single, stack]));
}

#[test]
fn cloud_discovery_requires_a_supported_api_version() {
    let server = Instance::start(BIN, &[]);
    for path in [
        "/metadata/endpoints",
        "/metadata/endpoints?api-version=",
        "/metadata/endpoints?api-version=1900-01-01",
        "/metadata/endpoints?other=api-version=2022-09-01",
        "/metadata/endpoints?api-version=2022-09-01&api-version=2022-09-01",
        "/metadata/endpoints?api-version=2022-09-01&api-version=1900-01-01",
        "/metadata/endpoints?api-version=2019-05-01&api-version=2019-05-01",
        "/metadata/endpoints?api-version=2022-09-01&api-version=2019-05-01",
    ] {
        let answer = server.send("resourceManager", "GET", path, &[]);
        assert_eq!(answer.status, 400, "{path}: {}", answer.text());
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "UnsupportedApiVersion");
        assert_eq!(
            error["message"],
            "Azure Double requires api-version=2022-09-01 or api-version=2019-05-01 exactly once for GET /metadata/endpoints."
        );
        let headers = answer.head.to_ascii_lowercase();
        assert!(!headers.contains("x-ms-failure-cause:"));
    }
}

/// A request to a path no provider serves gets the `501`, and its entry says nothing answered it,
/// with the listener's name as `start --output json` reports it.
#[test]
fn a_501_for_an_unserved_route_is_recorded_as_unrouted() {
    let server = Instance::start(BIN, &[]);
    let before = now();
    let answer = server.send("graph", "GET", "/nonesuch/path", &[]);
    assert_eq!(answer.status, 501, "{}", answer.text());

    let entries = list(&server, "?host=graph");
    assert_eq!(entries.len(), 1, "{entries:?}");
    let entry = &entries[0];
    let keys: BTreeSet<&str> = entry
        .as_object()
        .expect("an entry is an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, BTreeSet::from(FIELDS), "{entry}");
    assert_eq!(entry["host"], "graph");
    assert_eq!(entry["method"], "GET");
    assert_eq!(entry["path"], "/nonesuch/path");
    assert_eq!(entry["query"], "");
    assert_eq!(entry["status"], 501);
    assert_eq!(entry["answeredBy"], "unrouted");
    assert!(entry["durationMs"].as_u64().is_some(), "{entry}");
    let time = entry["time"].as_str().expect("a time");
    assert_utc_millis(time);
    assert!(time >= before.as_str(), "{time} is before {before}");
    assert!(time < later(1).as_str(), "{time} is in the future");
}

/// A fault rule's answer names the rule. Once the rule's count is spent, the same request reaches
/// the provider routes. The path is one that no Azure service API defines, so no provider serves
/// it and the listener gives its unrouted `501`.
#[test]
fn a_fault_rule_answer_is_recorded_with_the_rule_name() {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&[
        "fault", "set", "--name", "slow", "--path", UNROUTED, "--count", "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let throttled = server.send("graph", "GET", UNROUTED, &[]);
    assert_eq!(throttled.status, 429, "{}", throttled.text());
    let after = server.send("graph", "GET", UNROUTED, &[]);
    assert_eq!(after.status, 501, "{}", after.text());
    let body = after.json();
    assert_eq!(
        body,
        json!({ "error": {
            "code": "NotImplemented",
            "message": format!("Azure Double doesn't emulate GET {UNROUTED}."),
        }})
    );

    let entries = list(&server, "?host=graph");
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0]["status"], 429);
    assert_eq!(entries[0]["answeredBy"], "fault:slow");
    assert_eq!(entries[1]["status"], 501);
    assert_eq!(entries[1]["answeredBy"], "unrouted");

    let management = list(&server, "?host=portal");
    assert!(
        management
            .iter()
            .any(|entry| entry["path"] == "/api/management/faults/slow"
                && entry["method"] == "PUT"
                && entry["answeredBy"] == "management"),
        "{management:?}"
    );
}

/// Only `api-version` keeps its value. Every other value, and every header, never reaches the log.
#[test]
fn query_redaction_keeps_only_api_version() {
    let server = Instance::start(BIN, &[]);
    let secret = "s3cr3t-client-secret";
    let token = "eyJ0b2tlbiI6InNlY3JldCJ9";
    let path = format!(
        "/nonesuch?api-version=2023-07-01&client_secret={secret}&code=abc&flag&Api-Version=2020-01-01&empty=&{token}"
    );
    let answer = server.send(
        "authority",
        "POST",
        &path,
        &[("Authorization", &format!("Bearer {token}"))],
    );
    assert_eq!(answer.status, 501, "{}", answer.text());

    let entries = list(&server, "?host=authority");
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(
        entries[0]["query"],
        "api-version=2023-07-01&client_secret=REDACTED&code=REDACTED&REDACTED&Api-Version=2020-01-01&REDACTED&REDACTED"
    );
    let all = server
        .call("GET", "/api/management/requests", None, None)
        .text();
    assert!(!all.contains(secret), "{all}");
    assert!(!all.contains(token), "{all}");
    assert!(!all.contains("abc"), "{all}");
}

/// The log keeps the newest entries up to its documented size and drops the oldest.
#[test]
fn the_ring_keeps_only_the_newest_entries() {
    let server = Instance::start(BIN, &[]);
    let extra = 5;
    for index in 0..RING_SIZE + extra {
        let answer = server.send("keyVault", "GET", &format!("/bound/{index}"), &[]);
        assert_eq!(answer.status, 501, "{}", answer.text());
    }
    let entries = list(&server, "?host=keyVault");
    assert_eq!(entries.len(), RING_SIZE);
    assert_eq!(entries[0]["path"], format!("/bound/{extra}"));
    assert_eq!(
        entries[RING_SIZE - 1]["path"],
        format!("/bound/{}", RING_SIZE + extra - 1)
    );
    let all = list(&server, "");
    assert_eq!(all.len(), RING_SIZE, "older entries leave the whole log");
}

/// A reader that follows the log sends the last sequence it read as `after`. Each page holds the
/// oldest requests after it, numbered, and the command gives the same page. A list without
/// `after` keeps its fields.
#[test]
fn after_pages_forward_through_the_requests_by_sequence() {
    let server = Instance::start(BIN, &[]);
    for path in ["/one", "/two", "/three"] {
        assert_eq!(server.send("graph", "GET", path, &[]).status, 501);
    }

    let plain = list(&server, "?host=graph");
    assert!(
        plain.iter().all(|entry| entry.get("sequence").is_none()),
        "{plain:?}"
    );
    let first = list(&server, "?host=graph&after=0&limit=2");
    assert_eq!(paths(&first), ["/one", "/two"]);
    let one = first[0]["sequence"].as_u64().expect("a sequence");
    assert_eq!(first[1]["sequence"], one + 1);
    let next = list(&server, &format!("?host=graph&after={}&limit=2", one + 1));
    assert_eq!(paths(&next), ["/three"]);
    assert_eq!(next[0]["sequence"], one + 2);
    assert_eq!(
        list(&server, &format!("?host=graph&after={}", one + 2)),
        Vec::<Value>::new()
    );
    assert_eq!(
        server.run_json(&[
            "request", "list", "--host", "graph", "--after", "0", "--limit", "2"
        ]),
        Value::Array(first)
    );

    let answer = server.call("GET", "/api/management/requests?after=-1", None, None);
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(answer.json()["error"]["code"], "InvalidInput");
}

/// An Activity Log event names its request by sequence. A page that follows the log lists that
/// request with the same sequence and the correlation ID its answer carried, and `request show`
/// returns the same entry.
#[test]
fn an_activity_log_event_names_its_request_by_sequence() {
    let server = Instance::start(BIN, &[]);
    let correlation = "9b2d6c52-0000-4000-8000-000000000042";
    let header = format!("x-ms-correlation-request-id={correlation}");
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "conflict",
        "--host",
        "resourceManager",
        "--method",
        "PUT",
        "--path",
        "/subscriptions/*/resourceGroups/*",
        "--status",
        "409",
        "--body",
        r#"{"error":{"code":"Conflict","message":"The resource group is busy."}}"#,
        "--header",
        &header,
        "--count",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let group = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1";
    let answer = server.send(
        "resourceManager",
        "PUT",
        &format!("{group}?api-version=2021-04-01"),
        &[],
    );
    assert_eq!(answer.status, 409, "{}", answer.text());

    let events = server.run_json(&["monitor", "activity-log", "list"]);
    let [event] = events.as_array().expect("events").as_slice() else {
        panic!("one event: {events}");
    };
    assert_eq!(event["correlationId"], correlation);
    let sequence: u64 = event["properties"]["requestSequence"]
        .as_str()
        .and_then(|sequence| sequence.parse().ok())
        .expect("a sequence");
    let listed = list(&server, &format!("?after={}&limit=1", sequence - 1));
    let [entry] = listed.as_slice() else {
        panic!("one entry: {listed:?}");
    };
    assert_eq!(entry["sequence"], sequence);
    assert_eq!(entry["method"], "PUT");
    assert_eq!(entry["path"], group);
    assert_eq!(entry["status"], 409);
    assert_eq!(entry["answeredBy"], "fault:conflict");
    assert_eq!(entry["correlationId"], correlation);
    let shown = server.run_json(&["request", "show", "--sequence", &sequence.to_string()]);
    assert_eq!(&shown, entry);
    let api = server.call(
        "GET",
        &format!("/api/management/requests/{sequence}"),
        None,
        None,
    );
    assert_eq!(api.status, 200, "{}", api.text());
    assert_eq!(api.json(), shown);

    // An answer without the header shows no correlation ID.
    assert_eq!(server.send("graph", "GET", UNROUTED, &[]).status, 501);
    let unrouted = list(&server, &format!("?host=graph&after={sequence}"));
    assert_eq!(paths(&unrouted), [UNROUTED]);
    assert!(unrouted[0].get("correlationId").is_none(), "{unrouted:?}");
}

/// With `after` and in `request show`, an entry names the running service whose route matches its
/// host, method and path, also when a fault rule answers in front of that route. Key Vault and
/// Resource Manager share the `resourceManager` listener, and each request there names its own
/// service. A request no running service's route matches names none, and a list without `after`
/// keeps its fields.
#[test]
fn after_and_show_name_the_service_whose_route_matches() {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "vault-busy",
        "--host",
        "keyVault",
        "--path",
        "/secrets/*",
        "--body",
        r#"{"error":{"code":"Throttled","message":"The vault is busy."}}"#,
        "--count",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let output = server.run(&[
        "fault", "set", "--name", "nowhere", "--path", UNROUTED, "--count", "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let vault = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1/providers/Microsoft.KeyVault/vaults/vault1?api-version=2023-07-01";
    let sent = [
        (
            "keyVault",
            "/secrets/busy?api-version=7.4",
            "fault:vault-busy",
        ),
        (
            "keyVault",
            "/secrets/plain?api-version=7.4",
            "route:get-secret",
        ),
        ("resourceManager", vault, "route:vault-get"),
        (
            "resourceManager",
            "/metadata/endpoints?api-version=2022-09-01",
            "route:metadata",
        ),
        ("graph", UNROUTED, "fault:nowhere"),
        ("graph", "/nonesuch/path", "unrouted"),
    ];
    for (host, path, _) in &sent {
        server.send(host, "GET", path, &[]);
    }

    let entries: Vec<Value> = list(&server, "?after=0")
        .into_iter()
        .filter(|entry| entry["host"] != "portal")
        .collect();
    assert_eq!(entries.len(), sent.len(), "{entries:?}");
    let seen: Vec<(&str, Option<&str>)> = entries
        .iter()
        .map(|entry| {
            (
                entry["answeredBy"].as_str().expect("answeredBy"),
                entry
                    .get("service")
                    .map(|service| service.as_str().expect("a service is text")),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("fault:vault-busy", Some("key-vault")),
            ("route:get-secret", Some("key-vault")),
            ("route:vault-get", Some("key-vault")),
            ("route:metadata", Some("arm")),
            ("fault:nowhere", None),
            ("unrouted", None),
        ],
        "{entries:?}"
    );
    assert_eq!(entries[0]["status"], 429);
    assert_eq!(entries[5]["status"], 501);

    let sequence = entries[0]["sequence"].as_u64().expect("a sequence");
    let shown = server.run_json(&["request", "show", "--sequence", &sequence.to_string()]);
    assert_eq!(shown, entries[0]);
    assert_eq!(
        server.run_json(&["request", "list", "--after", "0", "--host", "keyVault"]),
        Value::Array(entries[..2].to_vec())
    );

    let plain = list(&server, "");
    assert!(
        plain
            .iter()
            .all(|entry| entry.get("service").is_none() && entry.get("client").is_none()),
        "{plain:?}"
    );
}

/// With `after` and in `request show`, an entry names its client with one of a fixed set of labels:
/// the first product token of `User-Agent` (RFC 9110, section 10.1.5) for a known tool, or the
/// language of an Azure SDK whose token starts `azsdk-<language>-`. A request without one, or with
/// any other first token, names no client, so nothing a client chose, a secret sent as the whole
/// header included, reaches the log.
#[test]
fn after_and_show_name_the_client_by_its_user_agent_product_token() {
    let server = Instance::start(BIN, &[]);
    let cases: [(Option<&str>, Option<&str>); 17] = [
        (None, None),
        (Some("curl/8.5.0"), Some("curl")),
        (
            Some(
                "azsdk-net-Security.KeyVault.Secrets/4.6.0 (.NET 8.0.1; Microsoft Windows 10.0.22631)",
            ),
            Some("azsdk-net"),
        ),
        (
            Some("azsdk-python-identity/1.19.0 Python/3.12.3 (Linux-6.6-x86_64)"),
            Some("azsdk-python"),
        ),
        (
            Some("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko)"),
            Some("Mozilla"),
        ),
        (Some("python-requests/2.32.3"), Some("python-requests")),
        (
            Some("AZURECLI/2.67.0 (MSI) azsdk-python-azure-mgmt-resource/23.1.1"),
            Some("AZURECLI"),
        ),
        (Some("python_requests"), None),
        (Some("ghp_16C7e42F292c6912E7710c838347Ae178B4a"), None),
        (Some("curlish/1.0"), None),
        (Some("azsdk-net-/1.0"), None),
        (Some("azsdk-cobol-client/1.0"), None),
        (Some("(compatible; probe)"), None),
        (Some("my+agent/1.0"), None),
        (Some("agent;secret=s3cret"), None),
        (Some("/1.0"), None),
        (Some("agent\u{e9}/1.0"), None),
    ];
    for (index, (agent, _)) in cases.iter().enumerate() {
        let headers: Vec<(&str, &str)> = agent.iter().map(|agent| ("User-Agent", *agent)).collect();
        let answer = server.send("graph", "GET", &format!("/client/{index}"), &headers);
        assert_eq!(answer.status, 501, "{agent:?}: {}", answer.text());
    }

    let entries = list(&server, "?host=graph&after=0");
    assert_eq!(entries.len(), cases.len(), "{entries:?}");
    for (index, ((agent, client), entry)) in cases.iter().zip(&entries).enumerate() {
        assert_eq!(entry["path"], format!("/client/{index}"));
        assert_eq!(
            entry.get("client").and_then(Value::as_str),
            *client,
            "{agent:?}: {entry}"
        );
        let shown = server.run_json(&[
            "request",
            "show",
            "--sequence",
            &entry["sequence"].to_string(),
        ]);
        assert_eq!(&shown, entry);
    }
    let all = server
        .call("GET", "/api/management/requests?after=0", None, None)
        .text();
    for leaked in [
        "s3cret",
        "compatible",
        "my+agent",
        "X11",
        "ghp_",
        "python_requests",
        "KeyVault",
        "python-identity",
        "curlish",
        "cobol",
    ] {
        assert!(!all.contains(leaked), "{leaked}: {all}");
    }
    assert!(
        list(&server, "?host=graph")
            .iter()
            .all(|entry| entry.get("client").is_none()),
        "a list without after keeps its fields"
    );
}

/// `request show` answers 404 for a sequence the log no longer holds or hasn't reached, and 400 for
/// one that isn't a request's number.
#[test]
fn request_show_refuses_a_sequence_the_log_does_not_hold() {
    let server = Instance::start(BIN, &[]);
    assert_eq!(server.send("graph", "GET", UNROUTED, &[]).status, 501);
    let first = list(&server, "?host=graph&after=0");
    let sequence = first[0]["sequence"].as_u64().expect("a sequence");
    let show = |sequence: &str| {
        server.call(
            "GET",
            &format!("/api/management/requests/{sequence}"),
            None,
            None,
        )
    };
    assert_eq!(show(&sequence.to_string()).json(), first[0]);

    let ahead = show(&(sequence + 100).to_string());
    assert_eq!(ahead.status, 404, "{}", ahead.text());
    assert_eq!(ahead.json()["error"]["code"], "NotFound");
    for invalid in ["0", "-1", "x"] {
        let answer = show(invalid);
        assert_eq!(answer.status, 400, "{invalid}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput");
    }

    for index in 0..RING_SIZE {
        server.send("keyVault", "GET", &format!("/bound/{index}"), &[]);
    }
    let gone = server.run(&["request", "show", "--sequence", &sequence.to_string()]);
    assert_eq!(gone.status.code(), Some(1));
    assert_eq!(
        stderr(&gone).trim_end(),
        format!(
            "NotFound: The request log does not hold request {sequence}. Run azure-double request list --after 0 to read the available entries."
        )
    );
}

/// Each filter narrows the entries, and the filters combine.
#[test]
fn each_filter_narrows_the_entries() {
    let server = Instance::start(BIN, &[]);
    for path in ["/one", "/two", "/three"] {
        assert_eq!(server.send("graph", "GET", path, &[]).status, 501);
    }
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "arm",
        "--host",
        "resourceManager",
        "--path",
        "/four",
        "--status",
        "503",
        "--body",
        "{\"error\":{\"code\":\"ServerBusy\"}}",
        "--count",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        server.send("resourceManager", "GET", "/four", &[]).status,
        503
    );

    let graph = list(&server, "?host=graph");
    assert_eq!(paths(&graph), ["/one", "/two", "/three"]);
    assert_eq!(
        paths(&list(&server, "?host=GRAPH")),
        ["/one", "/two", "/three"]
    );

    let unavailable = list(&server, "?status=503");
    assert_eq!(paths(&unavailable), ["/four"]);
    assert_eq!(unavailable[0]["host"], "resourceManager");

    assert_eq!(
        paths(&list(&server, "?host=graph&limit=2")),
        ["/two", "/three"]
    );
    assert_eq!(
        paths(&list(&server, "?host=graph&status=503")),
        Vec::<&str>::new()
    );

    let second = graph[1]["time"].as_str().expect("a time");
    let since = list(&server, &format!("?host=graph&since={second}"));
    let expected: Vec<&str> = graph
        .iter()
        .filter(|entry| entry["time"].as_str().expect("a time") >= second)
        .map(|entry| entry["path"].as_str().expect("a path"))
        .collect();
    assert_eq!(paths(&since), expected);
    assert!(expected.contains(&"/two") && expected.contains(&"/three"));
    assert_eq!(
        paths(&list(&server, "?host=graph&since=2999-01-01T00:00:00Z")),
        Vec::<&str>::new()
    );
    assert_eq!(
        list(&server, "?host=graph&since=2000-01-01T00:00:00Z").len(),
        3
    );

    for (query, needle) in [
        ("?host=nonesuch", "graph"),
        ("?status=teapot", "status"),
        ("?since=yesterday", "since"),
        ("?since=2026-13-01T00:00:00Z", "since"),
        ("?limit=0", "limit"),
        ("?limit=-1", "limit"),
        ("?color=blue", "color"),
        ("?host=graph&host=portal", "host"),
    ] {
        let answer = server.call(
            "GET",
            &format!("/api/management/requests{query}"),
            None,
            None,
        );
        assert_eq!(answer.status, 400, "{query}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{query}");
        let message = answer.json()["error"]["message"]
            .as_str()
            .expect("a message")
            .to_owned();
        assert!(message.contains(needle), "{query}: {message}");
    }
}

/// The status filter takes 100 to 599. A number that isn't an HTTP status code is refused rather
/// than matching nothing.
#[test]
fn the_status_filter_refuses_a_number_that_is_not_an_http_status_code() {
    let server = Instance::start(BIN, &[]);
    assert_eq!(server.send("graph", "GET", "/one", &[]).status, 501);
    for bound in ["100", "599"] {
        assert_eq!(
            paths(&list(&server, &format!("?host=graph&status={bound}"))),
            Vec::<&str>::new(),
            "{bound}"
        );
    }
    // 66037 is 501 in its low 16 bits, so a conversion that drops the others matches the request.
    for status in ["99", "600", "-1", "66037"] {
        let refusal = format!(
            "The status {status} isn't an HTTP status code. Send one from 100 to 599, such as 501."
        );
        let answer = server.call(
            "GET",
            &format!("/api/management/requests?status={status}"),
            None,
            None,
        );
        assert_eq!(answer.status, 400, "{status}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{status}");
        assert_eq!(answer.json()["error"]["message"], refusal, "{status}");
    }
    let output = server.run(&["request", "list", "--status", "600"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stdout, b"");
    assert_eq!(
        stderr(&output).trim_end(),
        "InvalidInput: The status 600 isn't an HTTP status code. Send one from 100 to 599, such as 501."
    );
}

/// The command sends its options as the API's query and prints what the API returns. Without
/// `--output json` it prints the same table `fault list` does.
#[test]
fn the_command_and_the_api_give_the_same_entries() {
    let server = Instance::start(BIN, &[]);
    for path in ["/a", "/b", "/c"] {
        assert_eq!(server.send("graph", "GET", path, &[]).status, 501);
    }
    let output = server.run(&[
        "request",
        "list",
        "--host",
        "graph",
        "--status",
        "501",
        "--since",
        "2000-01-01T00:00:00.000Z",
        "--limit",
        "2",
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let command: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let api = server.call(
        "GET",
        "/api/management/requests?host=graph&status=501&since=2000-01-01T00%3A00%3A00.000Z&limit=2",
        None,
        None,
    );
    assert_eq!(api.status, 200, "{}", api.text());
    assert_eq!(command, api.json());
    assert_eq!(paths(command.as_array().expect("an array")), ["/b", "/c"]);

    let output = server.run(&["request", "list", "--host", "graph"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    let mut lines = text.lines();
    let heading = lines.next().expect("a heading");
    for column in [
        "TIME",
        "HOST",
        "METHOD",
        "PATH",
        "QUERY",
        "STATUS",
        "ANSWERED-BY",
    ] {
        assert!(heading.contains(column), "{text}");
    }
    assert_eq!(lines.count(), 3, "{text}");
    assert!(text.contains("unrouted"), "{text}");

    let output = server.run(&["request", "list", "--host", "nonesuch"]);
    assert_ne!(output.status.code(), Some(0));
    assert!(stderr(&output).contains("graph"), "{}", stderr(&output));

    let listing = server.call("GET", "/api/management", None, None);
    let operation = listing.json()["operations"]
        .as_array()
        .expect("operations")
        .iter()
        .find(|operation| operation["command"] == "azure-double request list")
        .cloned()
        .expect("the request list operation");
    assert_eq!(operation["method"], "GET");
    assert_eq!(operation["path"], "/api/management/requests");
    assert_eq!(operation["command"], "azure-double request list");
    let input = operation["input"].as_array().expect("input");
    assert_eq!(input.len(), 5, "{operation}");
    for field in input {
        assert_eq!(field["in"], "query", "{field}");
    }
}

/// Requests that race lose no entry while the log holds fewer than its size.
#[test]
fn concurrent_requests_below_the_bound_lose_no_entries() {
    let server = Instance::start(BIN, &[]);
    let port = server.port("graph");
    let threads = 8;
    let each = 50;
    let workers: Vec<_> = (0..threads)
        .map(|thread| {
            thread::spawn(move || {
                for index in 0..each {
                    let answer = send(port, "GET", &format!("/race/{thread}/{index}"), &[], b"");
                    assert_eq!(answer.status, 501);
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("a worker finishes");
    }
    let entries = list(&server, "?host=graph");
    assert_eq!(entries.len(), threads * each);
    let seen: BTreeSet<String> = entries
        .iter()
        .map(|entry| entry["path"].as_str().expect("a path").to_owned())
        .collect();
    let sent: BTreeSet<String> = (0..threads)
        .flat_map(|thread| (0..each).map(move |index| format!("/race/{thread}/{index}")))
        .collect();
    assert_eq!(seen, sent);
}

/// `--request-log` appends each entry as one line of JSON, the same entries the API lists, after
/// any lines already in the file.
#[test]
fn the_json_lines_file_matches_the_ring() {
    let scratch = StateHome::new("request-log-matches");
    let path = scratch.path().join("log.jsonl");
    fs::write(&path, "{\"earlier\":true}\n").expect("the file is written");
    let server = Instance::start(BIN, &["--request-log", path.to_str().expect("UTF-8 path")]);
    assert_eq!(
        server
            .send("graph", "GET", "/x?api-version=1&key=v", &[])
            .status,
        501
    );
    assert_eq!(server.send("authority", "POST", "/y", &[]).status, 501);
    let output = server.run(&[
        "fault", "set", "--name", "z", "--path", "/z", "--count", "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(server.send("graph", "GET", "/z", &[]).status, 429);

    let ring = list(&server, "");
    let text = fs::read_to_string(&path).expect("the log is readable");
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("{\"earlier\":true}"));
    let file: Vec<Value> = lines
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}")))
        .collect();
    assert!(file.len() >= ring.len(), "{file:?}");
    assert_eq!(file[..ring.len()], ring[..]);
    assert!(
        file[ring.len()..]
            .iter()
            .all(|entry| entry["path"] == "/api/management/requests"),
        "only the listing itself comes after: {file:?}"
    );
    assert!(text.ends_with('\n'));
    assert!(text.contains("api-version=1&key=REDACTED"), "{text}");
    assert!(!text.contains("key=v"), "{text}");

    #[cfg(unix)]
    assert_a_new_log_is_private();
    drop(server);
}

/// A file that `--request-log` creates is readable and writable by its owner only.
#[cfg(unix)]
fn assert_a_new_log_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = StateHome::new("request-log-fresh");
    let fresh = scratch.path().join("log.jsonl");
    let second = Instance::start(BIN, &["--request-log", fresh.to_str().expect("UTF-8 path")]);
    assert_eq!(second.send("graph", "GET", "/p", &[]).status, 501);
    let mode = fs::metadata(&fresh)
        .expect("the log exists")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "{mode:o}");
}

/// Requests that race reach the `--request-log` file in the order the API lists them.
#[test]
fn concurrent_requests_reach_the_file_in_the_listed_order() {
    let scratch = StateHome::new("request-log-order");
    let path = scratch.path().join("log.jsonl");
    let server = Instance::start(BIN, &["--request-log", path.to_str().expect("UTF-8 path")]);
    let port = server.port("graph");
    let threads = 32;
    let each = 25;
    let workers: Vec<_> = (0..threads)
        .map(|thread| {
            thread::spawn(move || {
                for index in 0..each {
                    let answer = send(port, "GET", &format!("/order/{thread}/{index}"), &[], b"");
                    assert_eq!(answer.status, 501);
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("a worker finishes");
    }

    let ring = list(&server, "?host=graph");
    let text = fs::read_to_string(&path).expect("the log is readable");
    let file: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}")))
        .filter(|entry: &Value| entry["host"] == "graph")
        .collect();
    assert_eq!(ring.len(), threads * each);
    assert_eq!(paths(&file), paths(&ring));
    drop(server);
}

/// Without `--request-log` the log stays in memory, and a path that cannot be opened stops `start`
/// with a message that names the option.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn a_request_log_that_cannot_be_opened_stops_start() {
    let directory = env::temp_dir();
    let output = unseeded::command(BIN)
        .args([
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
        ])
        .args([
            "--authority-port",
            "0",
            "--graph-port",
            "0",
            "--key-vault-port",
            "0",
        ])
        .args(["--request-log", directory.to_str().expect("UTF-8 path")])
        .stdin(Stdio::null())
        .output()
        .expect("azure-double runs");
    assert_ne!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("--request-log"),
        "{}",
        stderr(&output)
    );

    let output = Command::new(BIN)
        .args(["start", "--request-log"])
        .stdin(Stdio::null())
        .output()
        .expect("azure-double runs");
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));

    let help = Command::new(BIN)
        .args(["start", "--help"])
        .output()
        .expect("azure-double runs");
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("--request-log <path>"),
        "{}",
        String::from_utf8_lossy(&help.stdout)
    );
}

/// When the file `--request-log` names can't be written any more, Azure Double warns once on
/// standard error, stops writing the file, and keeps answering requests and listing them. The file
/// here is a named pipe, because a write to one fails once nothing reads it.
#[cfg(unix)]
#[test]
fn a_request_log_that_cannot_be_written_warns_once_and_keeps_the_list() {
    let path = scratch("unwritable");
    let _ = fs::remove_file(&path);
    let pipe = Pipe::make(path);
    let path = &pipe.0;
    // Another process reads the pipe. Were it open in this one, a process that another test starts
    // at the same moment could hold a copy of it, and the writes below would succeed.
    let mut reader = Child::spawn(Command::new("head").args(["-n", "1"]).arg(path));

    let server = Instance::start(BIN, &["--request-log", path.to_str().expect("UTF-8 path")]);
    assert_eq!(server.send("graph", "GET", "/written", &[]).status, 501);
    let entry: Value = serde_json::from_str(&reader.line()).expect("the entry is JSON");
    assert_eq!(entry["path"], "/written", "{entry}");
    let (status, _, errors) = reader.exit_within(HANG_LIMIT);
    assert!(status.success(), "{errors}");

    for path in ["/first-failure", "/after-failure"] {
        assert_eq!(server.send("graph", "GET", path, &[]).status, 501, "{path}");
    }

    // The pipe can be written again, but its first line is the test's, not a later request's.
    // Opening it to read and write doesn't wait for another process to open it.
    let mut opened = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .expect("the pipe opens");
    assert_eq!(server.send("graph", "GET", "/writable", &[]).status, 501);
    opened
        .write_all(b"from the test\n")
        .expect("the pipe is writable");
    let mut line = String::new();
    BufReader::new(opened)
        .read_line(&mut line)
        .expect("the line is readable");
    assert_eq!(line, "from the test\n");

    let entries = list(&server, "?host=graph");
    assert_eq!(
        paths(&entries),
        ["/written", "/first-failure", "/after-failure", "/writable"]
    );
    let errors = server.stop();
    let warnings: Vec<_> = errors
        .lines()
        .filter(|line| line.contains("request log"))
        .collect();
    assert_eq!(warnings.len(), 1, "{errors}");
    assert!(
        warnings[0].starts_with(
            "warning: the request log file can't be written, so it stops recording here; the API still lists requests: "
        ),
        "{errors}"
    );
}

fn paths(entries: &[Value]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| entry["path"].as_str().expect("a path"))
        .collect()
}

/// Checks that `time` is `YYYY-MM-DDTHH:MM:SS.fffZ`.
fn assert_utc_millis(time: &str) {
    assert_eq!(time.len(), 24, "{time}");
    assert!(
        time.char_indices().all(|(index, character)| match index {
            4 | 7 => character == '-',
            10 => character == 'T',
            13 | 16 => character == ':',
            19 => character == '.',
            23 => character == 'Z',
            _ => character.is_ascii_digit(),
        }),
        "{time}"
    );
}

/// The current UTC time, to the second, in the log's format with no fraction, so it sorts before
/// any entry made in the same second.
fn now() -> String {
    later(0)
}

/// The UTC time `seconds` after the current second, written as [`now`] writes it.
fn later(seconds: u64) -> String {
    let seconds = SystemClock::new()
        .now()
        .system
        .duration_since(UNIX_EPOCH)
        .expect("after 1970")
        .as_secs()
        + seconds;
    let days = i64::try_from(seconds / 86_400).expect("in range");
    let rest = seconds % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// A file path in the temporary folder that no other test uses.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn scratch(name: &str) -> PathBuf {
    env::temp_dir().join(format!(
        "azure-double-request-log-{name}-{}.jsonl",
        std::process::id()
    ))
}

/// The entries `GET /api/management/requests` lists with this query.
fn list(server: &Instance, query: &str) -> Vec<Value> {
    let answer = server.call(
        "GET",
        &format!("/api/management/requests{query}"),
        None,
        None,
    );
    assert_eq!(answer.status, 200, "{query}: {}", answer.text());
    answer.json().as_array().cloned().expect("an array")
}
