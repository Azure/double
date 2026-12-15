//! Calls to a provider's routes run at the same time, each on a thread of its own, so the
//! provider's data must hold up when they change and read it together. Several clients create and
//! read items in the example provider's store at once, race to create one shared item, and list
//! the items through a management operation while they do, as clients of a service create a
//! resource and read it back. Every item is kept, exactly one of the racing creates wins, and the
//! item it created is the one everyone then reads. A call held in the provider doesn't hold up a
//! management operation.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

#[path = "support/https.rs"]
#[expect(
    dead_code,
    reason = "these tests need the server and the management command, not TLS"
)]
mod support;

use support::{HANG_LIMIT, Scratch, Server, manage};

/// How many clients send calls at the same time.
const CLIENTS: usize = 8;

/// How many items each client creates and reads back.
const ITEMS_EACH: usize = 6;

/// The item every client tries to create.
const CONTESTED: &str = "contested";

#[test]
fn concurrent_creates_and_reads_keep_every_item_and_let_one_create_win() {
    let state = Scratch::new("concurrent-stored");
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let portal = endpoints["portal"]
        .as_str()
        .expect("the portal has an origin")
        .to_owned();
    let port = resource_manager_port(endpoints);

    let start = Arc::new(Barrier::new(CLIENTS + 1));
    let clients: Vec<_> = (0..CLIENTS)
        .map(|client| {
            let start = Arc::clone(&start);
            thread::spawn(move || {
                start.wait();
                let contested = send(port, "PUT", CONTESTED, &format!("from-{client}"));
                for item in 0..ITEMS_EACH {
                    let name = format!("c{client}-i{item}");
                    let value = format!("value-{client}-{item}");
                    let (status, created) = send(port, "PUT", &name, &value);
                    assert_eq!(status, 201, "{created}");
                    let (status, read) = send(port, "GET", &name, "");
                    assert_eq!(status, 200, "{read}");
                    assert_eq!(read, json!({ "name": name, "value": value }));
                }
                (client, contested)
            })
        })
        .collect();
    // A management operation runs while the route calls do.
    start.wait();
    let listed = manage(&state, &portal, &["example", "item", "list"]);
    assert!(listed.is_array(), "{listed}");

    let mut winners = Vec::new();
    for client in clients {
        let (client, (status, body)) = client.join().expect("every client finishes");
        match status {
            201 => winners.push(client),
            409 => assert_eq!(body["error"]["code"], "Conflict", "{body}"),
            other => panic!("a racing create answered {other}: {body}"),
        }
    }
    assert_eq!(winners.len(), 1, "exactly one racing create wins");
    let (status, contested) = send(port, "GET", CONTESTED, "");
    assert_eq!(status, 200, "{contested}");
    assert_eq!(contested["value"], format!("from-{}", winners[0]));

    let listed = manage(&state, &portal, &["example", "item", "list"]);
    assert_eq!(names(&listed).len(), CLIENTS * ITEMS_EACH + 1, "{listed}");
}

/// A management operation finishes while a provider call is held in `handle`, and the call answers
/// only once the test releases it. The wait route holds the call until an item exists; the test
/// sees the call start through a management list, checks that the call is still held, and then
/// releases it with a management set.
#[test]
fn a_management_operation_finishes_while_a_provider_call_is_held() {
    let state = Scratch::new("concurrent-held");
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--graph-port",
            "0",
            "--key-vault-port",
            "0",
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let portal = endpoints["portal"]
        .as_str()
        .expect("the portal has an origin")
        .to_owned();
    let port = resource_manager_port(endpoints);

    let held = thread::spawn(move || send_to(port, "POST", "/example/v1.0/stored/gate/wait", ""));
    // The call is in `handle` once it has created its waiting item. Each look is a management
    // operation that finishes while the call is held.
    let started = (0..100).any(|_| {
        let listed = manage(&state, &portal, &["example", "item", "list"]);
        let started = names(&listed).contains(&"waiting-gate");
        if !started {
            thread::sleep(Duration::from_millis(50));
        }
        started
    });
    assert!(started, "the held call never started");
    assert!(
        !held.is_finished(),
        "the held call answered before the test released it: {:?}",
        held.join()
    );

    let opened = manage(
        &state,
        &portal,
        &[
            "example", "item", "set", "--name", "gate", "--value", "open",
        ],
    );
    assert_eq!(opened["name"], "gate", "{opened}");
    let (status, body) = held.join().expect("the held call finishes");
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, json!({ "name": "gate", "value": "open" }));
}

/// The names of the items in a management list.
fn names(listed: &Value) -> Vec<&str> {
    listed
        .as_array()
        .expect("the list is an array")
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect()
}

/// The port of the plain-HTTP Resource Manager listener that `start` reported.
fn resource_manager_port(endpoints: &Value) -> u16 {
    endpoints["resourceManager"]
        .as_str()
        .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .expect("the Resource Manager origin is http://127.0.0.1:<port>/")
}

/// Sends `method` to the item `name` with `body`, on a connection of its own, and returns the
/// status code and the JSON body.
fn send(port: u16, method: &str, name: &str, body: &str) -> (u16, Value) {
    send_to(port, method, &format!("/example/v1.0/stored/{name}"), body)
}

/// Sends `method` to `path` with `body`, on a connection of its own, and returns the status code
/// and the JSON body.
fn send_to(port: u16, method: &str, path: &str, body: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .expect("the request is sent");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("the response is text");
    let (head, body) = response
        .split_once("\r\n\r\n")
        .expect("the response has a header block");
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    (
        status,
        serde_json::from_str(body).expect("the body is JSON"),
    )
}
