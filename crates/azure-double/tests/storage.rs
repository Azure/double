//! Runs `azure-double start` and checks the Azure Blob Storage listener: it runs only when
//! `--blob-port` or `--blob-origin` selects it, readiness lists it as `blob`, and, until a
//! provider serves Blob's routes, it answers `501`.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process, readiness and one request"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::process::Command;

use child::{Child, HANG_LIMIT};
use instance::{Instance, send};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Blob's List Containers request, which a client sends to an account's Blob endpoint as
/// `GET /?comp=list`
/// (<https://learn.microsoft.com/en-us/rest/api/storageservices/list-containers2>).
const LIST_CONTAINERS: &str = "/?comp=list";

#[test]
fn the_port_option_runs_the_listener_and_readiness_lists_it() {
    let server = Instance::start(BIN, &["--blob-port", "0"]);
    let port = server.port("blob");
    assert_ne!(port, 0, "{}", server.ready);
    assert!(
        server.ready["hosts"]
            .as_array()
            .expect("a hosts list")
            .iter()
            .any(|entry| entry["service"] == "blob"),
        "{}",
        server.ready
    );

    assert_eq!(send(port, "GET", LIST_CONTAINERS, &[], &[]).status, 501);
}

#[test]
fn start_without_its_options_runs_no_blob_listener() {
    let server = Instance::start(BIN, &[]);
    let ready = &server.ready;
    assert!(ready["endpoints"].get("blob").is_none(), "{ready}");
    assert!(
        ready["hosts"]
            .as_array()
            .expect("a hosts list")
            .iter()
            .all(|entry| entry["service"] != "blob"),
        "{ready}"
    );
}

#[test]
fn start_help_describes_the_blob_options() {
    let mut process = Child::spawn(Command::new(BIN).args(["start", "--help"]));
    let (status, help, _) = process.exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(0));
    for (option, says) in [
        (
            "--blob-port <port>",
            "Run the Blob Storage listener on this plain-HTTP port. Off by default.",
        ),
        (
            "--blob-origin <origin>",
            "Serve the Blob Storage listener over HTTPS at <origin>.",
        ),
    ] {
        let line = help
            .lines()
            .find(|line| line.trim_start().starts_with(option))
            .unwrap_or_else(|| panic!("no {option} line in:\n{help}"));
        assert!(line.contains(says), "{line}");
    }
}
