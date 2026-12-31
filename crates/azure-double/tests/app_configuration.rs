//! Runs `azure-double start` and checks the Azure App Configuration listener: it runs only when
//! `--app-configuration-port` or `--app-configuration-origin` selects it, the management API
//! creates stores and returns their connection strings, and each store serves its key-values,
//! locks, and revisions path-style at `<listener origin><store>` to requests signed with its
//! access key (HMAC-SHA256).

use crate::support::child;
use crate::support::instance;
use std::process::Command;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::{digest, hmac};
use serde_json::{Value, json};

use child::{Child, HANG_LIMIT};
use instance::{Answer, Instance, send};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// The stable api-version of the data-plane specification that the provider emulates.
const VERSION: &str = "api-version=2026-04-01";

/// A store the management API created, with its access key.
struct Store {
    name: String,
    id: String,
    secret: Vec<u8>,
}

impl Store {
    /// Creates the store `name` through the management API and reads its connection string.
    fn create(server: &Instance, name: &str) -> Self {
        let created = server.call(
            "POST",
            "/api/management/app-configuration/stores",
            None,
            Some(&format!("{{\"name\":\"{name}\"}}")),
        );
        assert_eq!(created.status, 200, "{}", created.text());
        Self::from_record(name, &created.json())
    }

    fn from_record(name: &str, record: &Value) -> Self {
        let endpoint = server_endpoint(record);
        let connection = record["connectionString"]
            .as_str()
            .expect("a connection string");
        let part = |name: &str| {
            connection
                .split(';')
                .find_map(|part| part.strip_prefix(&format!("{name}=")))
                .unwrap_or_else(|| panic!("no {name} in the connection string"))
                .to_owned()
        };
        assert_eq!(part("Endpoint"), endpoint);
        Self {
            name: name.to_owned(),
            id: part("Id"),
            secret: STANDARD.decode(part("Secret")).expect("a base64 secret"),
        }
    }

    /// Sends a request to the store, signed with its access key the way
    /// `Azure.Data.AppConfiguration` 1.11.2 signs it: `date;host;x-ms-content-sha256`.
    fn send(
        &self,
        server: &Instance,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Answer {
        self.send_signed_with(server, &self.secret, method, path, headers, body)
    }

    /// Writes a key-value at `path` and returns its JSON.
    fn put(&self, server: &Instance, path: &str, body: &Value) -> Value {
        let body = body.to_string();
        let written = self.send(server, "PUT", path, &[], body.as_bytes());
        assert_eq!(written.status, 200, "{path}: {}", written.text());
        written.json()
    }

    /// Reads the JSON at `path`.
    fn get(&self, server: &Instance, path: &str) -> Value {
        let read = self.send(server, "GET", path, &[], &[]);
        assert_eq!(read.status, 200, "{path}: {}", read.text());
        read.json()
    }

    /// Checks that a `GET` of `path` answers the documented `400` that names `name`, and returns
    /// its detail.
    fn refused_argument(&self, server: &Instance, path: &str, name: &str) -> String {
        let refused = self.send(server, "GET", path, &[], &[]);
        assert_eq!(refused.status, 400, "{path}: {}", refused.text());
        let problem = refused.json();
        assert_eq!(
            problem["type"],
            "https://azconfig.io/errors/invalid-argument"
        );
        assert_eq!(problem["name"], name, "{path}");
        problem["detail"].as_str().expect("a detail").to_owned()
    }

    fn send_signed_with(
        &self,
        server: &Instance,
        secret: &[u8],
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Answer {
        let port = server.port("appConfiguration");
        let host = format!("127.0.0.1:{port}");
        let target = format!("/{}{path}", self.name);
        let date = "Tue, 01 Dec 2026 08:00:00 GMT";
        let hash = STANDARD.encode(digest::digest(&digest::SHA256, body));
        let text = format!("{method}\n{target}\n{date};{host};{hash}");
        let signature = STANDARD.encode(hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, secret),
            text.as_bytes(),
        ));
        let authorization = format!(
            "HMAC-SHA256 Credential={}&SignedHeaders=date;host;x-ms-content-sha256&Signature={signature}",
            self.id
        );
        let mut all = vec![
            ("Date", date),
            ("x-ms-content-sha256", hash.as_str()),
            ("Authorization", authorization.as_str()),
        ];
        all.extend_from_slice(headers);
        send(port, method, &target, &all, body)
    }
}

fn server_endpoint(record: &Value) -> String {
    record["endpoint"].as_str().expect("an endpoint").to_owned()
}

/// The text of `field` in each item of a page.
fn each<'a>(page: &'a Value, field: &str) -> Vec<&'a str> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item[field].as_str().unwrap_or_default())
        .collect()
}

fn start() -> Instance {
    Instance::start(BIN, &["--app-configuration-port", "0"])
}

#[test]
fn the_port_option_runs_the_listener_and_readiness_lists_it() {
    let server = start();
    let port = server.port("appConfiguration");
    assert_ne!(port, 0, "{}", server.ready);
    assert!(
        server.ready["hosts"]
            .as_array()
            .expect("a hosts list")
            .iter()
            .any(|entry| entry["service"] == "appConfiguration"),
        "{}",
        server.ready
    );
    // The listener serves stores under their names, so a path without one matches no route.
    assert_eq!(
        send(port, "GET", &format!("/kv?{VERSION}"), &[], &[]).status,
        501
    );
}

#[test]
fn start_without_its_options_runs_no_app_configuration_listener() {
    let server = Instance::start(BIN, &[]);
    let ready = &server.ready;
    assert!(
        ready["endpoints"].get("appConfiguration").is_none(),
        "{ready}"
    );
    assert!(
        ready["hosts"]
            .as_array()
            .expect("a hosts list")
            .iter()
            .all(|entry| entry["service"] != "appConfiguration"),
        "{ready}"
    );
}

#[test]
fn start_help_describes_the_app_configuration_options() {
    let mut process = Child::spawn(Command::new(BIN).args(["start", "--help"]));
    let (status, help, _) = process.exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(0));
    for (option, says) in [
        (
            "--app-configuration-port <port>",
            "Run the App Configuration listener on this plain-HTTP port. Off by default.",
        ),
        (
            "--app-configuration-origin <origin>",
            "Serve the App Configuration listener over HTTPS at <origin>.",
        ),
    ] {
        let line = help
            .lines()
            .find(|line| line.trim_start().starts_with(option))
            .unwrap_or_else(|| panic!("no {option} line in:\n{help}"));
        assert!(line.contains(says), "{line}");
    }
}

#[test]
fn the_management_api_and_command_create_and_show_stores() {
    let server = start();
    let created = server.run_json(&[
        "app-configuration",
        "store",
        "create",
        "--name",
        "contoso-settings",
    ]);
    let origin = server.endpoint("appConfiguration");
    assert_eq!(
        server_endpoint(&created),
        format!("{origin}contoso-settings")
    );
    let shown = server.run_json(&[
        "app-configuration",
        "store",
        "show",
        "--name",
        "contoso-settings",
    ]);
    assert_eq!(shown["connectionString"], created["connectionString"]);

    let other = Store::create(&server, "fabrikam-settings");
    assert_ne!(
        other.id,
        Store::from_record("contoso-settings", &created).id,
        "each store has its own key"
    );
    let again = server.call(
        "POST",
        "/api/management/app-configuration/stores",
        None,
        Some("{\"name\":\"contoso-settings\"}"),
    );
    assert_eq!(again.status, 409, "{}", again.text());
    let missing = server.call(
        "GET",
        "/api/management/app-configuration/stores/missing-store",
        None,
        None,
    );
    assert_eq!(missing.status, 404, "{}", missing.text());
    let invalid = server.call(
        "POST",
        "/api/management/app-configuration/stores",
        None,
        Some("{\"name\":\"a b\"}"),
    );
    assert_eq!(invalid.status, 400, "{}", invalid.text());
}

// covers: app-configuration PutKeyValue
// covers: app-configuration GetKeyValue
// covers: app-configuration DeleteKeyValue
#[test]
fn key_values_are_set_read_by_label_and_deleted() {
    let server = start();
    let store = Store::create(&server, "settings-one");
    let body = br#"{"value":"blue","content_type":"text/plain","tags":{"team":"web"}}"#;
    let set = store.send(&server, "PUT", &format!("/kv/color?{VERSION}"), &[], body);
    assert_eq!(set.status, 200, "{}", set.text());
    let written = set.json();
    assert_eq!(written["key"], "color");
    assert_eq!(written["label"], Value::Null);
    assert_eq!(written["value"], "blue");
    assert_eq!(written["content_type"], "text/plain");
    assert_eq!(written["tags"]["team"], "web");
    assert_eq!(written["locked"], false);
    let etag = written["etag"].as_str().expect("an etag").to_owned();
    assert_eq!(set.header("etag"), Some(format!("\"{etag}\"").as_str()));

    let read = store.send(&server, "GET", &format!("/kv/color?{VERSION}"), &[], &[]);
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(read.json(), written);

    // The same key under two labels keeps two key-values.
    for (label, value) in [("a", "red"), ("b", "green")] {
        let body = format!("{{\"value\":\"{value}\"}}");
        let path = format!("/kv/color?{VERSION}&label={label}");
        assert_eq!(
            store
                .send(&server, "PUT", &path, &[], body.as_bytes())
                .status,
            200
        );
    }
    let labeled = store.send(
        &server,
        "GET",
        &format!("/kv/color?{VERSION}&label=b"),
        &[],
        &[],
    );
    assert_eq!(labeled.json()["value"], "green");
    assert_eq!(labeled.json()["label"], "b");
    let unlabeled = store.send(
        &server,
        "GET",
        &format!("/kv/color?{VERSION}&label=%00"),
        &[],
        &[],
    );
    assert_eq!(unlabeled.json()["value"], "blue");

    // Another store doesn't see the key-value.
    let other = Store::create(&server, "settings-two");
    assert_eq!(
        other
            .send(&server, "GET", &format!("/kv/color?{VERSION}"), &[], &[])
            .status,
        404
    );

    let deleted = store.send(&server, "DELETE", &format!("/kv/color?{VERSION}"), &[], &[]);
    assert_eq!(deleted.status, 200);
    assert_eq!(deleted.json()["value"], "blue");
    let gone = store.send(&server, "GET", &format!("/kv/color?{VERSION}"), &[], &[]);
    assert_eq!((gone.status, gone.body.len()), (404, 0));
    assert_eq!(
        store
            .send(&server, "DELETE", &format!("/kv/color?{VERSION}"), &[], &[])
            .status,
        204
    );
    let kept = store.send(
        &server,
        "GET",
        &format!("/kv/color?{VERSION}&label=a"),
        &[],
        &[],
    );
    assert_eq!(kept.json()["value"], "red");
}

// covers: app-configuration PutKeyValue
// covers: app-configuration GetKeyValue
#[test]
fn key_values_are_written_and_read_on_conditions() {
    let server = start();
    let store = Store::create(&server, "settings-conditions");
    let set = store.send(
        &server,
        "PUT",
        &format!("/kv/color?{VERSION}"),
        &[],
        br#"{"value":"blue"}"#,
    );
    assert_eq!(set.status, 200, "{}", set.text());
    let etag = set.json()["etag"].as_str().expect("an etag").to_owned();

    // An add when the key-value exists, and an update with a stale ETag, change nothing.
    let add = store.send(
        &server,
        "PUT",
        &format!("/kv/color?{VERSION}"),
        &[("If-None-Match", "*")],
        br#"{"value":"x"}"#,
    );
    assert_eq!((add.status, add.body.len()), (412, 0));
    let stale = format!("\"{etag}x\"");
    let update = store.send(
        &server,
        "PUT",
        &format!("/kv/color?{VERSION}"),
        &[("If-Match", stale.as_str())],
        br#"{"value":"x"}"#,
    );
    assert_eq!((update.status, update.body.len()), (412, 0));
    let current = format!("\"{etag}\"");

    // A weak tag never satisfies `If-Match`, but names the key-value in `If-None-Match`.
    let weak = format!("W/{current}");
    for (method, condition) in [
        ("PUT", "If-Match"),
        ("DELETE", "If-Match"),
        ("GET", "If-Match"),
        ("PUT", "If-None-Match"),
        ("DELETE", "If-None-Match"),
    ] {
        let failed = store.send(
            &server,
            method,
            &format!("/kv/color?{VERSION}"),
            &[(condition, weak.as_str())],
            br#"{"value":"x"}"#,
        );
        assert_eq!(
            (failed.status, failed.body.len()),
            (412, 0),
            "{method} {condition}"
        );
    }
    let same = store.send(
        &server,
        "GET",
        &format!("/kv/color?{VERSION}"),
        &[("If-None-Match", weak.as_str())],
        &[],
    );
    assert_eq!((same.status, same.body.len()), (304, 0));
    assert_eq!(
        store.get(&server, &format!("/kv/color?{VERSION}")),
        set.json(),
        "a failed condition wrote"
    );
    let unchanged = store.send(
        &server,
        "GET",
        &format!("/kv/color?{VERSION}"),
        &[("If-None-Match", current.as_str())],
        &[],
    );
    assert_eq!((unchanged.status, unchanged.body.len()), (304, 0));
    let matched = store.send(
        &server,
        "PUT",
        &format!("/kv/color?{VERSION}"),
        &[("If-Match", current.as_str())],
        br#"{"value":"teal"}"#,
    );
    assert_eq!(matched.status, 200);
    assert_ne!(matched.json()["etag"], etag.as_str());
    let changed = store.send(
        &server,
        "GET",
        &format!("/kv/color?{VERSION}"),
        &[("If-None-Match", current.as_str())],
        &[],
    );
    assert_eq!(changed.json()["value"], "teal");
}

// covers: app-configuration GetKeyValues
#[test]
fn key_values_are_listed_by_filters_in_pages_with_selected_fields() {
    let server = start();
    let store = Store::create(&server, "settings-list");
    for (key, label) in [
        ("app:a", "prod"),
        ("app:b", "prod"),
        ("app:a", "test"),
        ("other", "prod"),
    ] {
        let path = format!("/kv/{key}?{VERSION}&label={label}");
        assert_eq!(
            store
                .send(&server, "PUT", &path, &[], br#"{"value":"v"}"#)
                .status,
            200
        );
    }
    for index in 0..105 {
        let path = format!("/kv/page:{index:03}?{VERSION}");
        assert_eq!(
            store
                .send(&server, "PUT", &path, &[], br#"{"value":"p"}"#)
                .status,
            200
        );
    }

    let filtered = store.send(
        &server,
        "GET",
        &format!("/kv?{VERSION}&key=app:*&label=prod&$select=key,label"),
        &[],
        &[],
    );
    assert_eq!(filtered.status, 200, "{}", filtered.text());
    let items = filtered.json()["items"].clone();
    let items = items.as_array().expect("items");
    assert_eq!(items.len(), 2, "{items:?}");
    for item in items {
        assert_eq!(item["label"], "prod");
        assert!(item.get("value").is_none(), "{item}");
        assert!(item.get("etag").is_none(), "{item}");
    }

    let mut keys = Vec::new();
    let mut path = format!("/kv?{VERSION}&key=page:*");
    loop {
        let page = store.send(&server, "GET", &path, &[], &[]);
        assert_eq!(page.status, 200, "{}", page.text());
        let body = page.json();
        keys.extend(
            body["items"]
                .as_array()
                .expect("items")
                .iter()
                .map(|item| item["key"].as_str().unwrap_or_default().to_owned()),
        );
        let Some(next) = body["@nextLink"].as_str() else {
            assert!(page.header("link").is_none());
            break;
        };
        assert_eq!(
            page.header("link"),
            Some(format!("<{next}>; rel=\"next\"").as_str())
        );
        assert!(next.contains("after="), "{next}");
        path = next.to_owned();
    }
    assert_eq!(keys.len(), 105);
    keys.dedup();
    assert_eq!(keys.len(), 105);
}

// covers: app-configuration PutLock
// covers: app-configuration DeleteLock
#[test]
fn a_locked_key_value_refuses_writes_until_it_is_unlocked() {
    let server = start();
    let store = Store::create(&server, "settings-lock");
    let path = format!("/kv/mode?{VERSION}");
    assert_eq!(
        store
            .send(&server, "PUT", &path, &[], br#"{"value":"v1"}"#)
            .status,
        200
    );
    assert_eq!(
        store
            .send(
                &server,
                "PUT",
                &format!("/locks/missing?{VERSION}"),
                &[],
                &[]
            )
            .status,
        404
    );

    let lock = store.send(&server, "PUT", &format!("/locks/mode?{VERSION}"), &[], &[]);
    assert_eq!(lock.status, 200);
    assert_eq!(lock.json()["locked"], true);
    let refused = store.send(&server, "PUT", &path, &[], br#"{"value":"v2"}"#);
    assert_eq!(refused.status, 409);
    assert!(
        refused
            .header("content-type")
            .unwrap_or_default()
            .starts_with("application/problem+json"),
        "{}",
        refused.head
    );
    assert_eq!(
        refused.json()["type"],
        "https://azconfig.io/errors/key-locked"
    );
    assert_eq!(refused.json()["status"], 409);
    assert_eq!(store.send(&server, "DELETE", &path, &[], &[]).status, 409);
    // A condition that also fails doesn't hide the lock.
    for condition in [("If-Match", "\"stale\""), ("If-None-Match", "*")] {
        for method in ["PUT", "DELETE"] {
            let refused = store.send(&server, method, &path, &[condition], br#"{"value":"v2"}"#);
            assert_eq!(refused.status, 409, "{method} {condition:?}");
        }
    }
    assert_eq!(
        store.send(&server, "GET", &path, &[], &[]).json()["value"],
        "v1"
    );

    let unlock = store.send(
        &server,
        "DELETE",
        &format!("/locks/mode?{VERSION}"),
        &[],
        &[],
    );
    assert_eq!(unlock.status, 200);
    assert_eq!(unlock.json()["locked"], false);
    let written = store.send(&server, "PUT", &path, &[], br#"{"value":"v3"}"#);
    assert_eq!(written.status, 200);
    assert_eq!(written.json()["value"], "v3");
}

// covers: app-configuration GetRevisions
#[test]
fn every_write_of_a_key_value_is_a_revision() {
    let server = start();
    let store = Store::create(&server, "settings-history");
    for value in ["v1", "v2", "v3"] {
        let body = format!("{{\"value\":\"{value}\"}}");
        assert_eq!(
            store
                .send(
                    &server,
                    "PUT",
                    &format!("/kv/tracked?{VERSION}"),
                    &[],
                    body.as_bytes()
                )
                .status,
            200
        );
    }
    assert_eq!(
        store
            .send(
                &server,
                "PUT",
                &format!("/kv/other?{VERSION}"),
                &[],
                br#"{"value":"o"}"#
            )
            .status,
        200
    );
    let revisions = store.send(
        &server,
        "GET",
        &format!("/revisions?{VERSION}&key=tracked"),
        &[],
        &[],
    );
    assert_eq!(revisions.status, 200, "{}", revisions.text());
    let body = revisions.json();
    let values: Vec<&str> = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["value"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(values, ["v3", "v2", "v1"]);
}

#[test]
fn a_request_signed_with_another_secret_or_unsigned_is_refused() {
    let server = start();
    let store = Store::create(&server, "settings-auth");
    let path = format!("/kv/color?{VERSION}");
    let wrong = store.send_signed_with(&server, b"another secret", "GET", &path, &[], &[]);
    assert_eq!(wrong.status, 401);
    assert_eq!(
        wrong.header("www-authenticate"),
        Some("HMAC-SHA256 error=\"invalid_token\" error_description=\"Invalid Signature\", Bearer")
    );
    let port = server.port("appConfiguration");
    let unsigned = send(port, "GET", &format!("/settings-auth{path}"), &[], &[]);
    assert_eq!(unsigned.status, 401);
    assert_eq!(
        unsigned.header("www-authenticate"),
        Some("HMAC-SHA256, Bearer")
    );
    let token = send(
        port,
        "GET",
        &format!("/settings-auth{path}"),
        &[("Authorization", "Bearer not.a.token")],
        &[],
    );
    assert_eq!(token.status, 401);
    assert_eq!(
        token.header("www-authenticate"),
        Some(
            "HMAC-SHA256, Bearer error=\"invalid_token\", error_description=\"Authorization token failed validation\""
        )
    );
    let other = Store::create(&server, "settings-other");
    let crossed = other.send(&server, "GET", &path, &[], &[]);
    assert_eq!(crossed.status, 404, "a store's own key reads it");
    let borrowed = Store {
        name: "settings-other".to_owned(),
        id: store.id.clone(),
        secret: store.secret.clone(),
    };
    assert_eq!(borrowed.send(&server, "GET", &path, &[], &[]).status, 401);
}

#[test]
fn a_version_the_store_does_not_serve_is_refused() {
    let server = start();
    let store = Store::create(&server, "settings-version");
    let cases = [
        ("", "API version is not specified"),
        ("?api-version=1.0", "Unsupported API version"),
        (
            "?api-version=2026-04-01&api-version=1.0",
            "Ambiguous API version",
        ),
    ];
    for (query, title) in cases {
        let path = format!("/kv/color{query}");
        let refused = store.send(&server, "PUT", &path, &[], b"{\"value\":\"red\"}");
        assert_eq!(refused.status, 400, "{path}");
        assert_eq!(
            refused.header("content-type"),
            Some("application/problem+json; charset=utf-8")
        );
        let problem = refused.json();
        assert_eq!(
            problem["type"],
            "https://azconfig.io/errors/invalid-argument"
        );
        assert_eq!(problem["title"], title);
        assert_eq!(problem["name"], "api-version");
        assert_eq!(problem["status"], 400);
    }
    let read = store.send(&server, "GET", &format!("/kv/color?{VERSION}"), &[], &[]);
    assert_eq!(read.status, 404, "a refused write stored the key-value");
}

#[test]
fn a_parameter_the_store_does_not_model_is_refused_by_name() {
    let server = start();
    let store = Store::create(&server, "settings-refused");
    let setting = format!("/kv/color?{VERSION}");
    let written = store.send(&server, "PUT", &setting, &[], b"{\"value\":\"red\"}");
    assert_eq!(written.status, 200, "{}", written.text());

    let list = format!("/kv?{VERSION}");
    let revisions = format!("/revisions?{VERSION}");
    let past = ("Accept-Datetime", "Tue, 01 Dec 2026 08:00:00 GMT");
    let any = ("If-None-Match", "*");
    let cases = [
        ("GET", format!("{list}&tags=team%3Dweb"), None, "tags"),
        ("GET", format!("{list}&snapshot=release"), None, "snapshot"),
        ("GET", list.clone(), Some(past), "accept-datetime"),
        ("GET", list.clone(), Some(("If-Match", "*")), "if-match"),
        ("GET", list, Some(any), "if-none-match"),
        ("GET", format!("{setting}&tags=team%3Dweb"), None, "tags"),
        ("GET", setting.clone(), Some(past), "accept-datetime"),
        ("GET", format!("{revisions}&tags=team%3Dweb"), None, "tags"),
        ("GET", revisions.clone(), Some(past), "accept-datetime"),
        ("GET", revisions, Some(("Range", "items=0-1")), "range"),
    ];
    for (method, path, header, name) in cases {
        let headers: Vec<(&str, &str)> = header.into_iter().collect();
        let refused = store.send(&server, method, &path, &headers, &[]);
        assert_eq!(refused.status, 501, "{method} {path} {headers:?}");
        let problem = refused.json();
        assert_eq!(problem["name"], name);
        let detail = problem["detail"].as_str().expect("a detail");
        assert!(
            detail.contains(&format!("doesn't emulate {name} on {method} /")),
            "{detail}"
        );
    }

    let token = [("Sync-Token", "jtqGc1I4=MDoyOA==;sn=28")];
    let read = store.send(&server, "GET", &setting, &token, &[]);
    assert_eq!(read.status, 200, "{}", read.text());
}

// covers: app-configuration PutKeyValue
// covers: app-configuration PutLock
// covers: app-configuration GetRevisions
#[test]
fn a_description_is_kept_by_reads_locks_and_revisions() {
    let server = start();
    let store = Store::create(&server, "settings-description");
    let path = format!("/kv/color?{VERSION}");
    let plain = store.put(&server, &path, &json!({"value": "red"}));
    assert_eq!(plain.get("description"), Some(&Value::Null));
    let body = json!({"value": "blue", "description": "The banner's color"});
    let written = store.put(&server, &path, &body);
    assert_eq!(written["description"], "The banner's color");
    assert_eq!(store.get(&server, &path), written);
    let selected = store.get(&server, &format!("{path}&$select=description"));
    assert_eq!(selected, json!({"description": "The banner's color"}));

    let lock = format!("/locks/color?{VERSION}");
    let locked = store.send(&server, "PUT", &lock, &[], &[]).json();
    assert_eq!(locked["description"], "The banner's color");
    let revisions = store.get(&server, &format!("/revisions?{VERSION}"));
    assert_eq!(
        each(&revisions, "description"),
        ["The banner's color", "The banner's color", ""]
    );
    assert_eq!(revisions["items"][0]["locked"], true);
    assert_eq!(revisions["items"][1]["locked"], false);
}

// covers: app-configuration GetKeyValue
// covers: app-configuration DeleteKeyValue
// covers: app-configuration PutLock
// covers: app-configuration DeleteLock
#[test]
fn reads_deletes_and_locks_follow_both_conditions() {
    let server = start();
    let store = Store::create(&server, "settings-guards");
    let path = format!("/kv/color?{VERSION}");
    let lock = format!("/locks/color?{VERSION}");
    let missing = format!("/kv/missing?{VERSION}");
    let written = store.put(&server, &path, &json!({"value": "blue"}));
    let etag = format!("\"{}\"", written["etag"].as_str().expect("an etag"));
    let matching = etag.as_str();
    for (method, path) in [
        ("GET", &path),
        ("DELETE", &path),
        ("PUT", &lock),
        ("DELETE", &lock),
    ] {
        let failed = store.send(&server, method, path, &[("If-Match", "\"stale\"")], &[]);
        assert_eq!(
            (failed.status, failed.body.len()),
            (412, 0),
            "{method} {path}"
        );
    }
    for (method, path) in [("DELETE", &path), ("PUT", &lock), ("DELETE", &lock)] {
        for tag in ["*", matching] {
            let failed = store.send(&server, method, path, &[("If-None-Match", tag)], &[]);
            assert_eq!(
                (failed.status, failed.body.len()),
                (412, 0),
                "{method} {path}"
            );
        }
    }
    assert_eq!(
        store.get(&server, &path),
        written,
        "a failed condition wrote"
    );

    let any = [("If-Match", "*")];
    assert_eq!(
        store.send(&server, "DELETE", &missing, &any, &[]).status,
        412
    );
    let none = [("If-None-Match", "*")];
    assert_eq!(
        store.send(&server, "DELETE", &missing, &none, &[]).status,
        204
    );
    let absent = format!("/locks/missing?{VERSION}");
    assert_eq!(store.send(&server, "PUT", &absent, &none, &[]).status, 404);

    // Conditions in two headers count as one list.
    let two = [("If-Match", "\"stale\""), ("If-Match", matching)];
    let locked = store.send(&server, "PUT", &lock, &two, &[]);
    assert_eq!(locked.status, 200, "{}", locked.text());
    let other = [("If-None-Match", matching)];
    let unlocked = store.send(&server, "DELETE", &lock, &other, &[]);
    assert_eq!(unlocked.status, 200, "{}", unlocked.text());
    let deleted = store.send(&server, "DELETE", &path, &other, &[]);
    assert_eq!(deleted.status, 200, "{}", deleted.text());
}

// covers: app-configuration PutKeyValue
// covers: app-configuration GetKeyValue
// covers: app-configuration DeleteKeyValue
// covers: app-configuration PutLock
// covers: app-configuration DeleteLock
#[test]
fn a_condition_names_a_key_value_only_by_its_whole_etag() {
    let server = start();
    let store = Store::create(&server, "settings-etags");
    let path = format!("/kv/color?{VERSION}");
    let lock = format!("/locks/color?{VERSION}");
    let written = store.put(&server, &path, &json!({"value": "blue"}));
    let etag = written["etag"].as_str().expect("an etag");
    let requests = [
        ("GET", &path),
        ("PUT", &path),
        ("DELETE", &path),
        ("PUT", &lock),
        ("DELETE", &lock),
    ];
    let body = br#"{"value":"red"}"#;

    // Each of these is one tag, whatever it has inside its quotes.
    let within = [
        format!("\"x,{etag}\""),
        format!("\"{etag},x\""),
        "\"x,*,x\"".to_owned(),
        "W/\"*\"".to_owned(),
        // RFC 9110 allows bytes from 0x80 in a tag.
        "\"\u{e9}\"".to_owned(),
    ];
    for tag in &within {
        for (method, path) in requests {
            let failed = store.send(&server, method, path, &[("If-Match", tag)], body);
            assert_eq!(
                (failed.status, failed.body.len()),
                (412, 0),
                "{method} {path} {tag}"
            );
        }
        let read = store.send(&server, "GET", &path, &[("If-None-Match", tag)], &[]);
        assert_eq!(read.status, 200, "{tag}: {}", read.text());
    }

    // Neither `*` nor a list of quoted tags.
    let malformed = [
        etag.to_owned(),
        format!("\"\"{etag}\"\""),
        format!("\"{etag}"),
        format!("\"{etag}\" \"x\""),
        format!("*, \"{etag}\""),
        "W/*".to_owned(),
        "\"bad tag\"".to_owned(),
        "\"bad\ttag\"".to_owned(),
        format!("\"{etag}\", \" \""),
        String::new(),
    ];
    for tag in &malformed {
        for (header, name) in [("If-Match", "if-match"), ("If-None-Match", "if-none-match")] {
            for (method, path) in requests {
                let refused = store.send(&server, method, path, &[(header, tag)], body);
                assert_eq!(refused.status, 400, "{method} {path} {header}: {tag}");
                assert_eq!(refused.json()["name"], name);
            }
        }
    }
    // The HTTP server refuses the other control characters before the provider reads them. It
    // closes the connection without reading a body, so these writes have none.
    for control in ["\u{1}", "\u{1f}", "\u{7f}"] {
        let tag = format!("\"bad{control}tag\"");
        for header in ["If-Match", "If-None-Match"] {
            let refused = store.send(&server, "PUT", &path, &[(header, &tag)], &[]);
            assert_eq!(refused.status, 400, "{header}: {tag:?}");
        }
    }
    assert_eq!(
        store.get(&server, &path),
        written,
        "a failed condition wrote"
    );

    // The current tag counts anywhere in a list.
    let list = format!("\"x,y\" ,, W/\"z\",\"{etag}\"");
    let read = store.send(&server, "GET", &path, &[("If-None-Match", &list)], &[]);
    assert_eq!(read.status, 304);
    let deleted = store.send(&server, "DELETE", &path, &[("If-Match", &list)], &[]);
    assert_eq!(deleted.status, 200, "{}", deleted.text());
}

// covers: app-configuration PutKeyValue
// covers: app-configuration GetKeyValue
// covers: app-configuration DeleteKeyValue
// covers: app-configuration PutLock
// covers: app-configuration DeleteLock
#[test]
fn a_quoted_wildcard_is_the_wildcard_as_microsoft_documents() {
    let server = start();
    let store = Store::create(&server, "settings-wildcard");
    let path = format!("/kv/color?{VERSION}");
    let lock = format!("/locks/color?{VERSION}");
    let exists = ("If-Match", "\"*\"");
    let absent = ("If-None-Match", "\"*\"");
    let mut value = 0;
    let mut check = |method: &str, path: &str, condition: (&str, &str), status: u16| {
        value += 1;
        let body = format!("{{\"value\":\"{value}\"}}");
        let answer = store.send(&server, method, path, &[condition], body.as_bytes());
        assert_eq!(answer.status, status, "{method} {path} {condition:?}");
    };

    // No key-value yet.
    check("PUT", &path, exists, 412);
    check("DELETE", &path, exists, 412);
    check("DELETE", &path, absent, 204);
    check("PUT", &path, absent, 200);

    // It exists now.
    let written = store.get(&server, &path);
    check("PUT", &path, absent, 412);
    check("DELETE", &path, absent, 412);
    check("PUT", &lock, absent, 412);
    check("DELETE", &lock, absent, 412);
    check("GET", &path, absent, 304);
    assert_eq!(
        store.get(&server, &path),
        written,
        "a failed condition wrote"
    );
    check("GET", &path, exists, 200);
    check("PUT", &lock, exists, 200);
    check("DELETE", &lock, exists, 200);
    check("PUT", &path, exists, 200);
    check("DELETE", &path, exists, 200);
    assert_eq!(store.send(&server, "GET", &path, &[], &[]).status, 404);
}

// covers: app-configuration PutKeyValue
#[test]
fn a_key_that_microsoft_rules_out_is_refused() {
    let server = start();
    let store = Store::create(&server, "settings-keys");
    for key in ["%25", "50%25", ".", ".."] {
        let path = format!("/kv/{key}?{VERSION}");
        let refused = store.send(&server, "PUT", &path, &[], br#"{"value":"v"}"#);
        assert_eq!(refused.status, 400, "{key}");
        assert_eq!(refused.json()["name"], "key", "{key}");
    }
    let all = store.get(&server, &format!("/kv?{VERSION}"));
    assert_eq!(all["items"], json!([]));
    store.put(
        &server,
        &format!("/kv/.app..name?{VERSION}"),
        &json!({"value": "v"}),
    );
}

#[test]
fn a_body_that_is_not_a_key_value_is_refused() {
    let server = start();
    let store = Store::create(&server, "settings-body");
    let path = format!("/kv/color?{VERSION}");
    for body in [
        "value",
        "[]",
        r#"{"value":1}"#,
        r#"{"description":[]}"#,
        r#"{"tags":{"team":1}}"#,
    ] {
        let refused = store.send(&server, "PUT", &path, &[], body.as_bytes());
        assert_eq!(refused.status, 400, "{body}");
        assert_eq!(refused.json()["name"], "body", "{body}");
    }
    assert_eq!(store.send(&server, "GET", &path, &[], &[]).status, 404);
}

// covers: app-configuration GetKeyValues
// covers: app-configuration GetRevisions
#[test]
fn filters_follow_the_documented_wildcards_and_refuse_the_rest() {
    let server = start();
    let store = Store::create(&server, "settings-filters");
    for (key, label) in [("app:a", "&label=pre-prod"), ("app:b", ""), ("web:a", "")] {
        let path = format!("/kv/{key}?{VERSION}{label}");
        store.put(&server, &path, &json!({"value": "v"}));
    }
    let list = format!("/kv?{VERSION}");
    let revisions = format!("/revisions?{VERSION}");
    for (query, keys) in [
        ("&key=*:a", vec!["web:a", "app:a"]),
        ("&key=*pp*", vec!["app:b", "app:a"]),
        ("&label=*prod", vec!["app:a"]),
        ("&label=", vec!["web:a", "app:b"]),
        ("&label=%00", vec!["web:a", "app:b"]),
    ] {
        let found = store.get(&server, &format!("{revisions}{query}"));
        assert_eq!(each(&found, "key"), keys, "{query}");
    }
    for query in ["&label=", "&label=%00"] {
        let found = store.get(&server, &format!("{list}{query}"));
        assert_eq!(each(&found, "key"), ["app:b", "web:a"], "{query}");
    }

    for (path, name, detail) in [
        (
            format!("{list}&key=*:a"),
            "key",
            "key(1): Invalid character",
        ),
        (
            format!("{list}&label=a*b"),
            "label",
            "label(2): Invalid character",
        ),
        (
            format!("{revisions}&key=a%5C"),
            "key",
            "key(2): Invalid character",
        ),
        (
            format!("{revisions}&label=a,b,c,d,e,f"),
            "label",
            "label: At most 5 values are allowed",
        ),
    ] {
        assert_eq!(store.refused_argument(&server, &path, name), detail);
    }
}

#[test]
fn unknown_fields_and_repeated_parameters_are_refused() {
    let server = start();
    let store = Store::create(&server, "settings-arguments");
    let setting = format!("/kv/color?{VERSION}");
    store.put(&server, &setting, &json!({"value": "blue"}));
    let list = format!("/kv?{VERSION}");
    let revisions = format!("/revisions?{VERSION}");
    for path in [&setting, &list, &revisions] {
        for select in [
            "&$select=key,colour",
            "&$select=",
            "&$select=key&$select=etag",
        ] {
            store.refused_argument(&server, &format!("{path}{select}"), "$select");
        }
        store.refused_argument(&server, &format!("{path}&label=a&label=b"), "label");
    }
    store.refused_argument(&server, &format!("{list}&key=a&key=b"), "key");
    assert_eq!(
        store.get(&server, &format!("{setting}&$select=key,value")),
        json!({"key": "color", "value": "blue"})
    );
}

// covers: app-configuration GetKeyValues
// covers: app-configuration GetRevisions
#[test]
fn paging_continues_when_key_values_change_between_pages() {
    let server = start();
    let store = Store::create(&server, "settings-paging");
    for index in 0..102 {
        let path = format!("/kv/page:{index:03}?{VERSION}");
        store.put(&server, &path, &json!({"value": "p"}));
    }
    let revisions = store.get(&server, &format!("/revisions?{VERSION}"));
    assert_eq!(each(&revisions, "key").len(), 100);
    let first = store.get(&server, &format!("/kv?{VERSION}"));
    assert_eq!(each(&first, "key").len(), 100);

    // The key-value that the token names goes away, and a new one appears before it.
    let named = format!("/kv/page:099?{VERSION}");
    assert_eq!(store.send(&server, "DELETE", &named, &[], &[]).status, 200);
    let earlier = format!("/kv/page:000a?{VERSION}");
    store.put(&server, &earlier, &json!({"value": "p"}));
    let next = first["@nextLink"].as_str().expect("a next page");
    let second = store.get(&server, next);
    assert_eq!(each(&second, "key"), ["page:100", "page:101"]);
    assert!(second.get("@nextLink").is_none());
    let history_link = revisions["@nextLink"].as_str().expect("a next page");
    let rest_of_history = store.get(&server, history_link);
    assert_eq!(each(&rest_of_history, "key"), ["page:001", "page:000"]);

    // A token is good only for its own list and its own store.
    let token = |link: &str| link.rsplit_once("after=").expect("a token").1.to_owned();
    let list = format!("/kv?{VERSION}&after=");
    let history = format!("/revisions?{VERSION}&after=");
    for path in [
        format!("{list}nonsense!"),
        format!("{list}{}", token(history_link)),
        format!("{history}{}", token(next)),
    ] {
        store.refused_argument(&server, &path, "after");
    }
    let other = Store::create(&server, "settings-paging-other");
    for path in [
        format!("{history}{}", token(history_link)),
        format!("{list}{}", token(next)),
    ] {
        other.refused_argument(&server, &path, "after");
    }

    // A token is a place in the list, so another filter continues from the same place.
    let filtered = format!("/kv?{VERSION}&key=page:10*&after={}", token(next));
    assert_eq!(
        each(&store.get(&server, &filtered), "key"),
        ["page:100", "page:101"]
    );
}

#[test]
fn a_malformed_signature_is_refused_with_its_documented_reason() {
    let server = start();
    let store = Store::create(&server, "settings-challenge");
    let port = server.port("appConfiguration");
    let id = &store.id;
    let date = ("x-ms-date", "Tue, 01 Dec 2026 08:00:00 GMT");
    let all = "x-ms-date;host;x-ms-content-sha256";
    let required = "[Credential][SignedHeaders][Signature] is required";
    let cases = [
        (format!("Credential={id}&SignedHeaders={all}"), required),
        (format!("Credential={id}&Signature=AAAA"), required),
        (format!("SignedHeaders={all}&Signature=AAAA"), required),
        (
            format!("Credential=unknown&SignedHeaders={all}&Signature=AAAA"),
            "Invalid Credential",
        ),
        (
            format!("Credential={id}&SignedHeaders=host;x-ms-content-sha256&Signature=AAAA"),
            "x-ms-date is required as a signed header",
        ),
        (
            format!("Credential={id}&SignedHeaders=x-ms-date;host&Signature=AAAA"),
            "x-ms-content-sha256 is required as a signed header",
        ),
        (
            format!("Credential={id}&SignedHeaders={all};x-extra&Signature=AAAA"),
            "Signed request header 'x-ms-content-sha256' is not provided",
        ),
    ];
    let refused = |store: &str, headers: &[(&str, &str)], reason: &str| {
        let target = format!("/{store}/kv/color?{VERSION}");
        let answer = send(port, "GET", &target, headers, &[]);
        assert_eq!(answer.status, 401, "{reason}");
        let challenge =
            format!("HMAC-SHA256 error=\"invalid_token\" error_description=\"{reason}\", Bearer");
        assert_eq!(answer.header("www-authenticate"), Some(challenge.as_str()));
    };
    for (parameters, reason) in cases {
        let authorization = format!("HMAC-SHA256 {parameters}");
        let headers = [date, ("Authorization", authorization.as_str())];
        refused("settings-challenge", &headers, reason);
    }
    let whole = format!("HMAC-SHA256 Credential={id}&SignedHeaders={all}&Signature=AAAA");
    let signed = ("Authorization", whole.as_str());
    refused("settings-challenge", &[signed], "Invalid access token date");
    refused(
        "settings-challenge",
        &[("x-ms-date", "yesterday"), signed],
        "Invalid access token date",
    );
    refused("missing-store", &[date, signed], "Invalid Credential");
}
