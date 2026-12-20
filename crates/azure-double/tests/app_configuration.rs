//! Runs `azure-double start` and checks the Azure App Configuration listener: it runs only when
//! `--app-configuration-port` or `--app-configuration-origin` selects it, readiness lists it as
//! `appConfiguration`, and, until a provider serves App Configuration's routes, it answers `501`.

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
/// App Configuration's list key-values request (`GetKeyValues`) at the stable api-version
/// `2026-04-01` of the data-plane specification.
const LIST_KEY_VALUES: &str = "/kv?api-version=2026-04-01";

#[test]
fn the_port_option_runs_the_listener_and_readiness_lists_it() {
    let server = Instance::start(BIN, &["--app-configuration-port", "0"]);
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

    assert_eq!(send(port, "GET", LIST_KEY_VALUES, &[], &[]).status, 501);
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
