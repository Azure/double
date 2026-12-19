//! Runs `start --seed` in executables built without the sign-in authority. One keeps no tenant
//! store: it doesn't declare the directory service, so it has nowhere to import a tenant document
//! and refuses the seed before any listener binds. The other keeps one, and the example provider
//! serves the authority's listener, so the seed imports but no one can sign in to its tenant.

#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
const WITH_DIRECTORY: &str = env!("CARGO_BIN_EXE_azure-double-example-with-directory");
/// The fictional Contoso tenant the directory's tests seed.
const SEED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../azure-double-directory/tests/seed/contoso.json"
);
const CONTOSO: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const PORTS: [&str; 10] = [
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
];
/// Bounds the wait, so a server that starts anyway fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);

#[test]
fn a_build_without_a_tenant_store_refuses_a_seed() {
    let mut child = unseeded::command(BIN)
        .args([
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
            "--seed",
            "contoso.json",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the example starts");
    for _ in 0..HANG_LIMIT.as_millis() / POLL.as_millis() {
        if child.try_wait().expect("the exit status").is_some() {
            break;
        }
        thread::sleep(POLL);
    }
    let _ = child.kill();
    let output = child.wait_with_output().expect("the output");
    let message = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{message}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        message,
        "Azure Double can't import the seed contoso.json: none of the services that start \
         keeps tenants. To start, leave out --seed.\n"
    );
}

/// Starts `executable` with `extra` options on free ports, and returns what it prints to standard
/// output up to and including the first line for which `last` is true, then stops it.
fn start_output(executable: &str, extra: &[&str], last: impl Fn(&str) -> bool) -> String {
    let mut child = unseeded::command(executable)
        .arg("start")
        .args(PORTS)
        .args(extra)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the example starts");
    let stdout = child.stdout.take().expect("standard output is piped");
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let mut output = String::new();
    loop {
        match lines.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) => {
                output.extend([line.as_str(), "\n"]);
                if last(&line) {
                    break;
                }
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the output ended early ({other:?}): {output}");
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    output
}

#[test]
fn another_provider_on_the_authority_listener_doesnt_let_anyone_sign_in_to_a_seeded_tenant() {
    let line = start_output(
        WITH_DIRECTORY,
        &["--seed", SEED, "--output", "json"],
        |_| true,
    );
    let ready: Value = serde_json::from_str(&line).expect("the ready line is JSON");
    let authority = ready["endpoints"]["authority"]
        .as_str()
        .expect("the authority listener listens")
        .trim_end_matches('/')
        .to_owned();
    let tenant = &ready["tenants"][0];
    assert_eq!(tenant["tenant"], CONTOSO, "{ready}");
    assert_eq!(tenant["authority"], Value::Null, "{ready}");
    assert!(!line.contains(&format!("{authority}/{CONTOSO}")), "{line}");

    let banner = start_output(WITH_DIRECTORY, &["--seed", SEED], |line| {
        line == "Press Ctrl+C to stop."
    });
    let section = format!(
        "\nSeeded tenants. The authority service isn't running, so no one can sign in to them:\n\n  \
         Contoso Harness\n    Tenant     {CONTOSO}\n    Authority  not running; this build has no \
         authority service\n"
    );
    assert!(banner.contains(&section), "{banner}");
    assert!(!banner.contains(&format!("/{CONTOSO}")), "{banner}");
}
