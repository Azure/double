//! Runs `azure-double start` and checks the Blob, Queue and Table Storage listeners:
//! each runs only when its port or origin option selects it, readiness lists it by its
//! host name, and a request no route matches answers `501`.

use crate::support::child;
use crate::support::instance;
use std::process::Command;

use child::{Child, HANG_LIMIT};
use instance::{Instance, send};

mod blob;
mod queue;
mod sas;
mod table;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

#[test]
fn storage_registers_its_accounts_page_and_serves_its_assets() {
    let server = Instance::start(BIN, &["--service", "storage"]);
    let answer = server.call("GET", "/api/portal/extensions", None, None);
    let descriptor: serde_json::Value = serde_json::from_slice(&answer.body).expect("descriptor");
    let storage = descriptor["extensions"]
        .as_array()
        .expect("extensions")
        .iter()
        .find(|extension| extension["provider"] == "storage")
        .expect("Storage contributes a portal page");
    let page = &storage["pages"][0];
    assert_eq!(page["title"], "Storage accounts");
    assert_eq!(page["id"], "accounts");
    assert_eq!(page["module"], "./extensions/storage/accounts.js");
    for path in [
        "/extensions/storage/accounts.js",
        "/extensions/storage/accounts.css",
        "/extensions/storage/detail.css",
    ] {
        let asset = server.call("GET", path, None, None);
        assert_eq!(asset.status, 200, "{path}");
        assert!(!asset.body.is_empty(), "{path}");
    }
}

/// One Azure Storage listener: its host name, which also names its options, and the account
/// listing request without its account path: List Containers
/// (<https://learn.microsoft.com/en-us/rest/api/storageservices/list-containers2>) and List Queues
/// (<https://learn.microsoft.com/en-us/rest/api/storageservices/list-queues1>), or Query Tables
/// (<https://learn.microsoft.com/en-us/rest/api/storageservices/query-tables>).
struct Listener {
    host: &'static str,
    label: &'static str,
    list: &'static str,
}

const LISTENERS: [Listener; 3] = [
    Listener {
        host: "blob",
        label: "Blob Storage",
        list: "/?comp=list",
    },
    Listener {
        host: "queue",
        label: "Queue Storage",
        list: "/?comp=list",
    },
    Listener {
        host: "table",
        label: "Table Storage",
        list: "/Tables",
    },
];

#[test]
fn the_port_option_runs_the_listener_and_readiness_lists_it() {
    for listener in LISTENERS {
        let server = Instance::start(BIN, &[&format!("--{}-port", listener.host), "0"]);
        let port = server.port(listener.host);
        assert_ne!(port, 0, "{}", server.ready);
        assert!(
            server.ready["hosts"]
                .as_array()
                .expect("a hosts list")
                .iter()
                .any(|entry| entry["service"] == listener.host),
            "{}",
            server.ready
        );

        assert_eq!(send(port, "GET", listener.list, &[], &[]).status, 501);
    }
}

#[test]
fn start_without_their_options_runs_no_storage_listener() {
    let server = Instance::start(BIN, &[]);
    let ready = &server.ready;
    for listener in LISTENERS {
        assert!(ready["endpoints"].get(listener.host).is_none(), "{ready}");
        assert!(
            ready["hosts"]
                .as_array()
                .expect("a hosts list")
                .iter()
                .all(|entry| entry["service"] != listener.host),
            "{ready}"
        );
    }
}

#[test]
fn start_help_describes_the_storage_options() {
    let mut process = Child::spawn(Command::new(BIN).args(["start", "--help"]));
    let (status, help, _) = process.exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(0));
    for listener in LISTENERS {
        for (option, says) in [
            (
                format!("--{}-port <port>", listener.host),
                format!(
                    "Run the {} listener on this plain-HTTP port. Off by default.",
                    listener.label
                ),
            ),
            (
                format!("--{}-origin <origin>", listener.host),
                format!(
                    "Serve the {} listener over HTTPS at <origin>.",
                    listener.label
                ),
            ),
        ] {
            let line = help
                .lines()
                .find(|line| line.trim_start().starts_with(&option))
                .unwrap_or_else(|| panic!("no {option} line in:\n{help}"));
            assert!(line.contains(&says), "{line}");
        }
    }
}
