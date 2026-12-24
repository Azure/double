//! Runs `azure-double start` and checks the Azure Storage listeners, Blob Storage and Queue
//! Storage: each runs only when its port or origin option selects it, readiness lists it by its
//! host name, and, until a provider serves its routes, it answers `501`.

use crate::support::child;
use crate::support::instance;
use std::process::Command;

use child::{Child, HANG_LIMIT};
use instance::{Instance, send};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

#[test]
fn azure_storage_start_help_does_not_require_podman() {
    let mut group = Child::spawn(Command::new(BIN).args(["--help"]));
    let (status, help, _) = group.exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(0));
    assert!(help.contains("azure-storage"), "{help}");

    let mut start = Child::spawn(
        Command::new(BIN)
            .args(["azure-storage", "start", "--help"])
            .env("PATH", ""),
    );
    let (status, help, error) = start.exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(0), "{error}");
    for option in [
        "--blob-port",
        "--queue-port",
        "--table-port",
        "--skip-api-version-check",
    ] {
        assert!(help.contains(option), "{help}");
    }
}

#[test]
fn azure_storage_start_reports_invalid_options_before_looking_for_podman() {
    let mut start = Child::spawn(
        Command::new(BIN)
            .args(["azure-storage", "start", "--queue-port", "0"])
            .env("PATH", ""),
    );
    let (status, _, error) = start.exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(2), "{error}");
    assert!(error.contains("Invalid port for --queue-port"), "{error}");
}

#[cfg(unix)]
#[test]
fn azure_storage_start_reports_missing_podman() {
    let mut start = Child::spawn(
        Command::new(BIN)
            .args(["azure-storage", "start"])
            .env("PATH", ""),
    );
    let (status, _, error) = start.exit_within(HANG_LIMIT);
    assert_eq!(status.code(), Some(1), "{error}");
    assert!(error.contains("Install Podman"), "{error}");
}

#[cfg(unix)]
#[test]
fn azure_storage_start_passes_the_pinned_offline_launch_to_podman() {
    let bin = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("storage-runtime-{}", std::process::id()));
    std::fs::create_dir(&bin).expect("a private directory");
    let podman = bin.join("podman");
    std::os::unix::fs::symlink("/bin/echo", &podman).expect("an argument recorder");
    let mut start = Child::spawn(
        Command::new(BIN)
            .args([
                "azure-storage",
                "start",
                "--queue-port",
                "23001",
                "--skip-api-version-check",
            ])
            .env("PATH", &bin),
    );
    let (status, args, error) = start.exit_within(HANG_LIMIT);
    std::fs::remove_file(podman).expect("remove the recorder");
    std::fs::remove_dir(bin).expect("remove its directory");
    assert_eq!(status.code(), Some(0), "{error}");
    let expected = [
        "run",
        "--rm",
        "--pull=never",
        "--http-proxy=false",
        "--publish",
        "127.0.0.1:10000:10000",
        "--publish",
        "127.0.0.1:23001:10001",
        "--publish",
        "127.0.0.1:10002:10002",
        "mcr.microsoft.com/azure-storage/azurite@sha256:c26024d62bf4a5b88a40968afd217234c00e1fc9a4790dc6105d1ca7979f6eec",
        "azurite",
        "--blobHost",
        "0.0.0.0",
        "--queueHost",
        "0.0.0.0",
        "--tableHost",
        "0.0.0.0",
        "--inMemoryPersistence",
        "--silent",
        "--disableTelemetry",
        "--skipApiVersionCheck",
    ];
    assert!(args.split_whitespace().eq(expected), "{args}");
}

/// One Azure Storage listener: its host name, which also names its options, and the request that
/// lists an account's resources there, which each service's reference documents as
/// `GET /?comp=list`: List Containers
/// (<https://learn.microsoft.com/en-us/rest/api/storageservices/list-containers2>) and List Queues
/// (<https://learn.microsoft.com/en-us/rest/api/storageservices/list-queues1>).
struct Listener {
    host: &'static str,
    label: &'static str,
    list: &'static str,
}

const LISTENERS: [Listener; 2] = [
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
