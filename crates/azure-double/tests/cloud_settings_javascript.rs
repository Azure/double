//! Shows that the JavaScript SDK's Resource Manager client, built from the settings `azure-double
//! cloud settings --output json` prints, can't validate Azure Double's authority and refuses to
//! sign in, as the snippet's printed gap says. On a machine with no network, a client run after
//! the printed root trust line, with the printed environment and the printed snippet, unchanged,
//! with only the application's own service principal added, asks Microsoft's public cloud about
//! the authority, the request fails, and the client lists nothing.
//!
//! The test needs `sh`, Node.js and npm on `PATH`, builds only with the `engine` feature, and fails
//! when any is missing. It also needs a machine with no network: the test fails when any network
//! interface other than loopback exists. The client installs the packages its lock file pins from
//! npm's cache alone, so fill the cache first, with network access, by running
//! `npm ci --ignore-scripts` in `crates/azure-double/tests/clients/cloud_settings_javascript`.
//! Then run it with
//! `cargo test --locked -p azure-double --features engine --test cloud_settings_javascript`.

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

use printed_settings::{DISCOVERY_HOST, printed_lines, text};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

/// The client's package, its lock file, and its program, which reads the client from the snippet.
const CLIENT_FILES: [(&str, &str); 3] = [
    (
        "package.json",
        include_str!("clients/cloud_settings_javascript/package.json"),
    ),
    (
        "package-lock.json",
        include_str!("clients/cloud_settings_javascript/package-lock.json"),
    ),
    (
        "list-subscriptions.mjs",
        include_str!("clients/cloud_settings_javascript/list-subscriptions.mjs"),
    ),
];

/// `printed.mjs`: the imports the snippet needs, the snippet, and the client it builds.
fn printed_file(snippet: &str) -> String {
    format!(
        "import {{ DefaultAzureCredential }} from \"@azure/identity\";\n\
         import {{ SubscriptionClient }} from \"@azure/arm-resources-subscriptions\";\n\n\
         {snippet}\n\nexport {{ client }};\n"
    )
}

/// Installs the locked packages in `client` from npm's cache alone.
fn install(client: &Path) {
    let output = Command::new("npm")
        .args([
            "ci",
            "--offline",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
        ])
        .current_dir(client)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("could not start npm: {error}"));
    assert_eq!(
        output.status.code(),
        Some(0),
        "the locked packages install from npm's cache:\n{}{}",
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
        "javascript",
        "exec node list-subscriptions.mjs",
    )
}

#[test]
fn the_printed_javascript_client_cannot_validate_the_authority_and_lists_nothing() {
    printed_settings::assert_no_network();
    let (state, client) = printed_settings::directories("cloud-settings-javascript");
    for (name, contents) in CLIENT_FILES {
        fs::write(client.join(name), contents).expect("the client file is written");
    }
    install(&client);

    let instance = printed_settings::start(BIN, &state);
    let settings = printed_settings::settings(BIN, instance.endpoint("portal"), &state);
    let javascript = &settings["clients"]["javascript"];
    let snippet = javascript["snippet"]
        .as_str()
        .expect("the JavaScript snippet");
    let gap = javascript["gap"].as_str().expect("the JavaScript gap");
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

    fs::write(client.join("printed.mjs"), printed_file(snippet)).expect("the snippet is written");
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
}
