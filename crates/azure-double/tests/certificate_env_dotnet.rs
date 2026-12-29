//! Shows that the settings `azure-double certificate env` prints let a .NET `HttpClient`
//! connect to an HTTPS listener that serves a leaf of the installation root, with certificate
//! validation on; that .NET still trusts the system's roots with those settings; and that no
//! trust store changes.
//!
//! The test needs `sh`, and `dotnet` from the .NET 10 SDK or later, on `PATH`, builds only with
//! the `engine` feature, and fails when either command is missing. The client restores no
//! packages, so it runs without a network. Run it with
//! `cargo test --locked -p azure-double --features engine --test certificate_env_dotnet`.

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

/// The client: an `HttpClient` request, then a chain build for a root from the system bundle.
const CLIENT: &str = include_str!("clients/https_get.cs");

/// A `NuGet` configuration with no package sources, so the client never reaches a network.
const NUGET_CONFIG: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<configuration>\n  \
                            <packageSources>\n    <clear />\n  </packageSources>\n</configuration>\n";

/// Where Debian, Ubuntu, Fedora, and Azure Linux keep the system's bundle of trusted roots.
const BUNDLES: [&str; 2] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
];

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs `script` in `sh` in `directory`, with `azure-double` as `$AZURE_DOUBLE` and the state in
/// `state_home`.
fn sh(script: &str, directory: &Path, state_home: &Path) -> Output {
    Command::new("sh")
        .args(["-c", script])
        .current_dir(directory)
        .env_remove("SSL_CERT_DIR")
        .env_remove("SSL_CERT_FILE")
        .env("AZURE_DOUBLE", env!("CARGO_BIN_EXE_azure-double"))
        .env("XDG_STATE_HOME", state_home)
        .env("DOTNET_NOLOGO", "1")
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("could not start sh: {error}"))
}

/// Checks that `output` succeeded and printed `lines`, in order, among its lines.
fn assert_printed(output: &Output, lines: &[&str]) {
    let stdout = text(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{stdout}{}",
        text(&output.stderr)
    );
    let mut printed = stdout.lines();
    for line in lines {
        assert!(
            printed.any(|printed| printed.starts_with(line)),
            "expected a line starting {line:?}:\n{stdout}{}",
            text(&output.stderr)
        );
    }
}

#[test]
fn http_client_trusts_the_root_with_the_env_settings_and_no_store_changes() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("env-dotnet");
    if directory.exists() {
        fs::remove_dir_all(&directory).expect("the old test directory is removable");
    }
    let state_home = directory.join("state");
    let client = directory.join("client");
    fs::create_dir_all(&state_home).expect("the state home is created");
    fs::set_permissions(&state_home, fs::Permissions::from_mode(0o700)).expect("mode 0700");
    fs::create_dir_all(&client).expect("the client directory is created");
    fs::write(client.join("https_get.cs"), CLIENT).expect("the client is written");
    fs::write(client.join("NuGet.config"), NUGET_CONFIG).expect("the NuGet configuration");
    let bundle = BUNDLES
        .into_iter()
        .find(|bundle| Path::new(bundle).is_file())
        .expect("a system bundle of trusted roots");

    let before = trust_stores();
    let env = sh(r#""$AZURE_DOUBLE" certificate env"#, &client, &state_home);
    assert_eq!(env.status.code(), Some(0), "{}", text(&env.stderr));
    assert_eq!(
        changes(&before, &trust_stores()),
        Vec::<String>::new(),
        "env changed no trust store"
    );

    let port = https_server::serve(&state_home.join("azure-double"));
    let run = format!("dotnet run https_get.cs -- https://localhost:{port}/ {bundle}");

    let without = sh(&format!("exec {run}"), &client, &state_home);
    assert_printed(
        &without,
        &[
            "request failed: SecureConnectionError",
            "bundle root trusted: True",
        ],
    );

    let before = trust_stores();
    let with = sh(
        &format!(r#"eval "$("$AZURE_DOUBLE" certificate env)" && exec {run}"#),
        &client,
        &state_home,
    );
    assert_printed(&with, &["response: ok", "bundle root trusted: True"]);
    assert_eq!(
        changes(&before, &trust_stores()),
        Vec::<String>::new(),
        "the client changed no trust store"
    );
}
