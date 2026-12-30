//! Shows that the Python SDK's Resource Manager client, built from the settings `azure-double
//! cloud settings --output json` prints, can't validate Azure Double's authority and refuses to
//! sign in, as the snippet's printed gap says. On a machine with no network, a client run after
//! the printed root trust line, with the printed environment, the Python entry's own environment,
//! and the printed snippet, unchanged, with only the application's own service principal added,
//! asks Microsoft's public cloud about the authority, the request fails, and the client lists
//! nothing. It then shows that Python Requests, from the same pinned packages, connects to Azure
//! Double with certificate checks on with the Python entry's own environment, and fails the
//! certificate check without it.
//!
//! The test needs `sh` and Python 3 with pip on `PATH`, builds only with the `engine` feature, and
//! fails when either is missing. It also needs a machine with no network: the test fails when any
//! network interface other than loopback exists. The client installs the packages its
//! requirements file pins, by hash, with no package index, from the directory `PIP_FIND_LINKS`
//! names. Download them there first, with network access:
//! `python3 -m pip download --require-hashes -d <directory> -r
//! crates/azure-double/tests/clients/cloud_settings_python/requirements.txt`.
//! Then run it with `PIP_FIND_LINKS=<directory> cargo test --locked -p azure-double --features
//! engine --test cloud_settings_python`.

#![cfg(target_os = "linux")]

#[expect(dead_code, reason = "this test uses only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "this test needs only the process, its portal and its API"
)]
mod instance;
#[path = "support/printed_settings.rs"]
mod printed_settings;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use printed_settings::{DISCOVERY_HOST, TENANT, printed_lines, text};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

/// The client's pinned requirements and its program, which reads the client from the snippet.
const CLIENT_FILES: [(&str, &str); 2] = [
    (
        "requirements.txt",
        include_str!("clients/cloud_settings_python/requirements.txt"),
    ),
    (
        "list_subscriptions.py",
        include_str!("clients/cloud_settings_python/list_subscriptions.py"),
    ),
];

/// `printed.py`: the imports the snippet needs, then the snippet.
fn printed_file(snippet: &str) -> String {
    format!(
        "from azure.identity import DefaultAzureCredential\n\
         from azure.mgmt.resource.subscriptions import SubscriptionClient\n\n{snippet}\n"
    )
}

/// Installs the pinned packages into `site` in `client`, with no package index.
fn install(client: &Path) {
    let output = Command::new("python3")
        .args([
            "-m",
            "pip",
            "install",
            "--disable-pip-version-check",
            "--quiet",
            "--no-index",
            "--require-hashes",
            "--target",
            "site",
            "-r",
            "requirements.txt",
        ])
        .current_dir(client)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("could not start python3: {error}"));
    assert_eq!(
        output.status.code(),
        Some(0),
        "the pinned packages install from the directory PIP_FIND_LINKS names:\n{}{}",
        text(&output.stdout),
        text(&output.stderr)
    );
}

fn run_client(client: &Path, state: &Path, settings: &Value) -> Output {
    printed_settings::run(
        BIN,
        client,
        state,
        settings,
        "python",
        "PYTHONPATH=site exec python3 list_subscriptions.py",
    )
}

#[test]
fn the_printed_python_client_cannot_validate_the_authority_and_lists_nothing() {
    printed_settings::assert_no_network();
    let (state, client) = printed_settings::directories("cloud-settings-python");
    for (name, contents) in CLIENT_FILES {
        fs::write(client.join(name), contents).expect("the client file is written");
    }
    install(&client);

    let instance = printed_settings::start(BIN, &state);
    let settings = printed_settings::settings(BIN, instance.endpoint("portal"), &state);
    let python = &settings["clients"]["python"];
    let snippet = python["snippet"].as_str().expect("the Python snippet");
    let gap = python["gap"].as_str().expect("the Python gap");
    for said in [
        "can't validate Azure Double's authority",
        "AZURE_AUTHORITY_HOST",
        "asks Microsoft's public cloud",
        "instance discovery",
        "when that request fails, as with no network, it refuses too",
    ] {
        assert!(
            gap.contains(said),
            "the gap says {said:?}, as the run shows:\n{gap}"
        );
    }

    fs::write(client.join("printed.py"), printed_file(snippet)).expect("the snippet is written");
    let output = run_client(&client, &state, &settings);
    let stdout = text(&output.stdout);
    let report = format!("{stdout}{}", text(&output.stderr));
    assert_ne!(output.status.code(), Some(0), "{report}");
    assert_eq!(
        printed_lines(&stdout),
        [format!("hosts: {DISCOVERY_HOST}")],
        "as printed, the credential asks {DISCOVERY_HOST} about the authority, the request \
         fails, and the client lists nothing:\n{report}"
    );

    // The client above stops before it connects to Azure Double, so this shows separately that
    // Requests trusts Azure Double with the Python entry's environment, and not without it.
    let authority = instance.endpoint("authority").trim_end_matches('/');
    let url = format!("{authority}/{TENANT}/v2.0/.well-known/openid-configuration");
    let without = probe(&client, &url, &Value::Null);
    let error = text(&without.stderr);
    assert_ne!(without.status.code(), Some(0), "{error}");
    assert!(error.contains("CERTIFICATE_VERIFY_FAILED"), "{error}");
    let with = probe(&client, &url, &python["environment"]);
    assert_eq!(with.status.code(), Some(0), "{}", text(&with.stderr));
    assert_eq!(text(&with.stdout).trim(), "200");
}

/// Gets `url` with the installed Requests, with certificate checks on, in an environment that
/// holds `PATH`, the installed packages and the variables in `environment`, and nothing else.
#[expect(
    clippy::disallowed_methods,
    reason = "the probe runs the Python that the machine has"
)]
fn probe(client: &Path, url: &str, environment: &Value) -> Output {
    let mut command = Command::new("python3");
    command
        .args([
            "-c",
            "import requests, sys; print(requests.get(sys.argv[1], timeout=10).status_code)",
            url,
        ])
        .current_dir(client)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("PATH is set"))
        .env("PYTHONPATH", "site")
        .stdin(Stdio::null());
    for (name, value) in environment.as_object().into_iter().flatten() {
        command.env(name, value.as_str().expect("a variable's value"));
    }
    command.output().expect("python3 runs")
}
