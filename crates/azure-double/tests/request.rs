//! Runs `azure-double start` and reads its request log the way a person diagnosing a failing client
//! does: every listener records each request it answers, and `azure-double request list` or
//! `GET /api/management/requests` shows the newest entries. `start --request-log <path>` also
//! appends each entry to a file as one line of JSON.

#[path = "support/unseeded.rs"]
mod unseeded;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use azure_double_ambient::SystemClock;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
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
    let server = Server::start(&[
        "--devops-port",
        "0",
        "--managed-identity-origin",
        "http://127.0.0.1:0",
    ]);
    let names: BTreeSet<_> = server
        .endpoints
        .as_object()
        .expect("endpoints")
        .keys()
        .map(String::as_str)
        .collect();
    assert!(names.contains("devOps") && names.contains("managedIdentity"));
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
    }

    for host in ["devOps", "managedIdentity"] {
        server.send(host, "GET", UNROUTED, &[]);
    }
    for host in ["devOps", "managedIdentity"] {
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
    let server = Server::start(&[]);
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
    let entries = server.list("?host=resourceManager");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["answeredBy"], "route:metadata");
    assert_eq!(entries[0]["query"], "api-version=2022-09-01");
    assert_eq!(
        server.send("resourceManager", "POST", path, &[]).status,
        405
    );
    assert_eq!(server.send("graph", "GET", path, &[]).status, 501);
}

#[test]
fn cloud_discovery_requires_a_supported_api_version() {
    let server = Server::start(&[]);
    for path in [
        "/metadata/endpoints",
        "/metadata/endpoints?api-version=",
        "/metadata/endpoints?api-version=1900-01-01",
        "/metadata/endpoints?other=api-version=2022-09-01",
        "/metadata/endpoints?api-version=2022-09-01&api-version=2022-09-01",
        "/metadata/endpoints?api-version=2022-09-01&api-version=1900-01-01",
    ] {
        let answer = server.send("resourceManager", "GET", path, &[]);
        assert_eq!(answer.status, 400, "{path}: {}", answer.text());
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "UnsupportedApiVersion");
        assert_eq!(
            error["message"],
            "Azure Double requires api-version=2022-09-01 exactly once for GET /metadata/endpoints."
        );
        let headers = answer.head.to_ascii_lowercase();
        assert!(!headers.contains("x-ms-failure-cause:"));
    }
}

/// A request to a path no provider serves gets the `501`, and its entry says nothing answered it,
/// with the listener's name as `start --output json` reports it.
#[test]
fn a_501_for_an_unserved_route_is_recorded_as_unrouted() {
    let server = Server::start(&[]);
    let before = now();
    let answer = server.send("graph", "GET", "/nonesuch/path", &[]);
    assert_eq!(answer.status, 501, "{}", answer.text());

    let entries = server.list("?host=graph");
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
    let server = Server::start(&[]);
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

    let entries = server.list("?host=graph");
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0]["status"], 429);
    assert_eq!(entries[0]["answeredBy"], "fault:slow");
    assert_eq!(entries[1]["status"], 501);
    assert_eq!(entries[1]["answeredBy"], "unrouted");

    let management = server.list("?host=portal");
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
    let server = Server::start(&[]);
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

    let entries = server.list("?host=authority");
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
    let server = Server::start(&[]);
    let extra = 5;
    for index in 0..RING_SIZE + extra {
        let answer = server.send("keyVault", "GET", &format!("/bound/{index}"), &[]);
        assert_eq!(answer.status, 501, "{}", answer.text());
    }
    let entries = server.list("?host=keyVault");
    assert_eq!(entries.len(), RING_SIZE);
    assert_eq!(entries[0]["path"], format!("/bound/{extra}"));
    assert_eq!(
        entries[RING_SIZE - 1]["path"],
        format!("/bound/{}", RING_SIZE + extra - 1)
    );
    let all = server.list("");
    assert_eq!(all.len(), RING_SIZE, "older entries leave the whole log");
}

/// Each filter narrows the entries, and the filters combine.
#[test]
fn each_filter_narrows_the_entries() {
    let server = Server::start(&[]);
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

    let graph = server.list("?host=graph");
    assert_eq!(paths(&graph), ["/one", "/two", "/three"]);
    assert_eq!(
        paths(&server.list("?host=GRAPH")),
        ["/one", "/two", "/three"]
    );

    let unavailable = server.list("?status=503");
    assert_eq!(paths(&unavailable), ["/four"]);
    assert_eq!(unavailable[0]["host"], "resourceManager");

    assert_eq!(
        paths(&server.list("?host=graph&limit=2")),
        ["/two", "/three"]
    );
    assert_eq!(
        paths(&server.list("?host=graph&status=503")),
        Vec::<&str>::new()
    );

    let second = graph[1]["time"].as_str().expect("a time");
    let since = server.list(&format!("?host=graph&since={second}"));
    let expected: Vec<&str> = graph
        .iter()
        .filter(|entry| entry["time"].as_str().expect("a time") >= second)
        .map(|entry| entry["path"].as_str().expect("a path"))
        .collect();
    assert_eq!(paths(&since), expected);
    assert!(expected.contains(&"/two") && expected.contains(&"/three"));
    assert_eq!(
        paths(&server.list("?host=graph&since=2999-01-01T00:00:00Z")),
        Vec::<&str>::new()
    );
    assert_eq!(
        server.list("?host=graph&since=2000-01-01T00:00:00Z").len(),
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

/// The command sends its options as the API's query and prints what the API returns. Without
/// `--output json` it prints the same table `fault list` does.
#[test]
fn the_command_and_the_api_give_the_same_entries() {
    let server = Server::start(&[]);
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
    assert_eq!(input.len(), 4, "{operation}");
    for field in input {
        assert_eq!(field["in"], "query", "{field}");
    }
}

/// Requests that race lose no entry while the log holds fewer than its size.
#[test]
fn concurrent_requests_below_the_bound_lose_no_entries() {
    let server = Server::start(&[]);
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
    let entries = server.list("?host=graph");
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
    let path = scratch("matches");
    fs::write(&path, "{\"earlier\":true}\n").expect("the file is written");
    let server = Server::start(&["--request-log", path.to_str().expect("UTF-8 path")]);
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

    let ring = server.list("");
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
    {
        use std::os::unix::fs::PermissionsExt;
        let fresh = scratch("fresh");
        let _ = fs::remove_file(&fresh);
        let second = Server::start(&["--request-log", fresh.to_str().expect("UTF-8 path")]);
        assert_eq!(second.send("graph", "GET", "/p", &[]).status, 501);
        let mode = fs::metadata(&fresh)
            .expect("the log exists")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        drop(second);
        let _ = fs::remove_file(&fresh);
    }
    drop(server);
    let _ = fs::remove_file(&path);
}

/// Requests that race reach the `--request-log` file in the order the API lists them.
#[test]
fn concurrent_requests_reach_the_file_in_the_listed_order() {
    let path = scratch("order");
    let _ = fs::remove_file(&path);
    let server = Server::start(&["--request-log", path.to_str().expect("UTF-8 path")]);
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

    let ring = server.list("?host=graph");
    let text = fs::read_to_string(&path).expect("the log is readable");
    let file: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}")))
        .filter(|entry: &Value| entry["host"] == "graph")
        .collect();
    assert_eq!(ring.len(), threads * each);
    assert_eq!(paths(&file), paths(&ring));
    drop(server);
    let _ = fs::remove_file(&path);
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

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// An instance started by a test, with the endpoints from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    child: Child,
    endpoints: Value,
}

impl Server {
    fn start(extra: &[&str]) -> Self {
        let mut args = vec!["start"];
        for option in [
            "--portal-port",
            "--resource-manager-port",
            "--authority-port",
            "--graph-port",
            "--key-vault-port",
        ] {
            args.extend([option, "0"]);
        }
        args.extend(["--output", "json"]);
        args.extend(extra);
        let mut child = unseeded::command(BIN)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                panic!("the server printed no first line ({other:?}); standard error: {stderr}");
            }
        };
        let ready: Value =
            serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        Self {
            child,
            endpoints: ready["endpoints"].clone(),
        }
    }

    fn endpoint(&self, host: &str) -> &str {
        self.endpoints[host]
            .as_str()
            .unwrap_or_else(|| panic!("an endpoint for {host}: {}", self.endpoints))
    }

    fn port(&self, host: &str) -> u16 {
        let endpoint = self.endpoint(host);
        endpoint
            .strip_prefix("http://127.0.0.1:")
            .or_else(|| endpoint.strip_prefix("http://localhost:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{endpoint} is a loopback HTTP endpoint with a port"))
    }

    /// Sends a request with no body to the listener of `host`.
    fn send(&self, host: &str, method: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        send(self.port(host), method, path, headers, b"")
    }

    /// Calls the management API the way a script does.
    fn call(&self, method: &str, path: &str, if_match: Option<&str>, body: Option<&str>) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        if let Some(version) = if_match {
            headers.push(("If-Match", version));
        }
        send(
            self.port("portal"),
            method,
            path,
            &headers,
            body.unwrap_or_default().as_bytes(),
        )
    }

    /// The entries `GET /api/management/requests` lists with this query.
    fn list(&self, query: &str) -> Vec<Value> {
        let answer = self.call(
            "GET",
            &format!("/api/management/requests{query}"),
            None,
            None,
        );
        assert_eq!(answer.status, 200, "{query}: {}", answer.text());
        answer.json().as_array().cloned().expect("an array")
    }

    /// Runs a generated command against this instance.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .args(["--portal", self.endpoint("portal")])
            .stdin(Stdio::null())
            .output()
            .expect("azure-double runs")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A response: the status code, the header block, and the body.
struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {}", self.text()))
    }

    fn text(&self) -> String {
        format!("{}\n\n{}", self.head, String::from_utf8_lossy(&self.body))
    }
}

/// Sends one HTTP/1.1 request with these headers and a `Host` header.
fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut lines = vec![
        format!("{method} {path} HTTP/1.1"),
        format!("Host: 127.0.0.1:{port}"),
    ];
    lines.extend(
        headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}")),
    );
    lines.push(format!("Content-Length: {}", body.len()));
    lines.push("Connection: close\r\n\r\n".to_owned());
    stream
        .write_all(lines.join("\r\n").as_bytes())
        .expect("the head is sent");
    stream.write_all(body).expect("the body is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the listener answers");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a header block");
    let head = String::from_utf8(response[..end].to_vec()).expect("text");
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status code");
    Answer {
        status,
        head,
        body: response[end + 4..].to_vec(),
    }
}
