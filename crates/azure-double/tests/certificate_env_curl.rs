//! Shows that curl, a released client, connects with certificate validation on to an HTTPS
//! listener that serves a leaf of the installation root, both with the settings `azure-double
//! certificate env` prints, which change no trust store, and with the certificate `azure-double
//! certificate export` writes.
//!
//! The test needs `sh` and `curl` on `PATH`, builds only with the `engine` feature, and fails
//! when either command is missing. Run it with
//! `cargo test --locked -p azure-double --features engine --test certificate_env_curl`.

#![cfg(target_os = "linux")]

#[path = "support/https_server.rs"]
mod https_server;
#[path = "support/trust_stores.rs"]
mod trust_stores;

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use trust_stores::{changes, trust_stores};

/// curl's exit code when it can't verify the server's certificate.
const PEER_FAILED_VERIFICATION: i32 = 60;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs `script` in `sh` with `azure-double` as `$AZURE_DOUBLE` and the state in `state_home`.
fn sh(script: &str, state_home: &Path) -> Output {
    Command::new("sh")
        .args(["-c", script])
        .env_remove("SSL_CERT_DIR")
        .env_remove("SSL_CERT_FILE")
        .env_remove("CURL_CA_BUNDLE")
        .env_remove("NODE_EXTRA_CA_CERTS")
        .env("AZURE_DOUBLE", env!("CARGO_BIN_EXE_azure-double"))
        .env("XDG_STATE_HOME", state_home)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("could not start sh: {error}"))
}

/// An empty state home for one test, openable only by its owner.
fn state_home(test: &str) -> PathBuf {
    let state_home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    if state_home.exists() {
        fs::remove_dir_all(&state_home).expect("the old state is removable");
    }
    fs::create_dir_all(&state_home).expect("the state home is created");
    fs::set_permissions(&state_home, fs::Permissions::from_mode(0o700)).expect("mode 0700");
    state_home
}

#[test]
fn curl_trusts_the_root_with_the_env_settings_and_no_store_changes() {
    let state_home = state_home("env-curl");
    let before = trust_stores();

    let env = sh(r#""$AZURE_DOUBLE" certificate env"#, &state_home);
    assert_eq!(env.status.code(), Some(0), "{}", text(&env.stderr));
    let port = https_server::serve(&state_home.join("azure-double"));
    let url = format!("https://localhost:{port}/");

    let without = sh(&format!("exec curl -sS --max-time 20 {url}"), &state_home);
    assert_eq!(
        without.status.code(),
        Some(PEER_FAILED_VERIFICATION),
        "curl rejects the leaf without the settings: {}",
        text(&without.stderr)
    );

    let with = sh(
        &format!(
            r#"eval "$("$AZURE_DOUBLE" certificate env)" && exec curl -sS --fail --max-time 20 {url}"#
        ),
        &state_home,
    );
    assert_eq!(
        (with.status.code(), text(&with.stdout)),
        (Some(0), "ok".to_owned()),
        "{}",
        text(&with.stderr)
    );

    assert_eq!(
        changes(&before, &trust_stores()),
        Vec::<String>::new(),
        "no trust store changed"
    );
}

#[test]
fn curl_trusts_the_exported_root_certificate() {
    let state_home = state_home("export-curl");
    let exported = state_home.join("exported-root.pem");
    let export = sh(
        r#""$AZURE_DOUBLE" certificate export > "$XDG_STATE_HOME/exported-root.pem""#,
        &state_home,
    );
    assert_eq!(export.status.code(), Some(0), "{}", text(&export.stderr));
    let port = https_server::serve(&state_home.join("azure-double"));

    let with = sh(
        &format!(
            "exec curl -sS --fail --max-time 20 --cacert '{}' https://localhost:{port}/",
            exported.display()
        ),
        &state_home,
    );
    assert_eq!(
        (with.status.code(), text(&with.stdout)),
        (Some(0), "ok".to_owned()),
        "{}",
        text(&with.stderr)
    );
}
