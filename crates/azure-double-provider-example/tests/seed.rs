//! Runs `start --seed` in an executable whose services keep no tenant store: it doesn't declare the
//! directory service, so it has nowhere to import a tenant document and refuses the seed before any
//! listener binds.

#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use std::process::Stdio;
use std::thread;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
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
