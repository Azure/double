//! Runs every scenario of the Git acceptance driver,
//! `tests/acceptance/azure-devops/git_smart_http.rs`, against one Azure Double that this test
//! starts.
//!
//! The test needs `git` and `curl` on `PATH`, builds only with the `engine` feature, and fails
//! when either command is missing. It uses whichever Git release it finds. Run it with
//! `cargo test --locked -p azure-double --features engine --test devops_git`.

#[expect(dead_code, reason = "this test uses only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[expect(dead_code, reason = "this test uses only part of the instance helper")]
#[path = "support/instance.rs"]
mod instance;
#[expect(dead_code, reason = "this test uses only part of the TLS client")]
#[path = "support/tls_client.rs"]
mod tls_client;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use instance::Instance;
use serde_json::Value;
use tls_client::StateHome;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

/// Builds the driver, an example of this package, beside the executable under test, and returns the
/// path Cargo reports for it.
fn driver() -> PathBuf {
    let target = Path::new(BIN)
        .ancestors()
        .nth(2)
        .expect("the executable is in a profile directory of the target directory");
    let built = succeeded(
        Command::new(env!("CARGO"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["build", "--locked", "--message-format=json"])
            .args(["--features", "engine", "--example", "devops_git_smart_http"])
            .arg("--target-dir")
            .arg(target),
    );
    String::from_utf8(built.stdout)
        .expect("Cargo's messages are UTF-8")
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["target"]["name"] == "devops_git_smart_http")
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
        .expect("Cargo reports the driver's path")
}

/// The first `git` on `PATH`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test runs the Git that the machine has"
)]
fn git() -> PathBuf {
    let path = env::var_os("PATH").expect("PATH is set");
    env::split_paths(&path)
        .map(|directory| directory.join(format!("git{}", env::consts::EXE_SUFFIX)))
        .find(|git| git.is_file())
        .expect("install Git before running engine tests")
}

fn succeeded(command: &mut Command) -> Output {
    let output = command.output().expect("the command starts");
    assert!(output.status.success(), "{command:?}: {}", text(&output));
    output
}

/// What a command printed, standard output first.
fn text(output: &Output) -> String {
    String::from_utf8_lossy(&[output.stdout.as_slice(), &output.stderr].concat()).into_owned()
}

/// Runs the driver's scenario `name`, and returns what it printed if it failed.
fn failure(driver: &Path, name: &str, settings: &[(&str, &str)]) -> Option<String> {
    let output = Command::new(driver)
        .args(["--test", name])
        .envs(settings.iter().copied())
        .output()
        .expect("the driver starts");
    (!output.status.success()).then(|| format!("{name}: {}", text(&output)))
}

#[test]
fn released_git_scenarios() {
    let driver = driver();
    let git = git();
    let version = text(&succeeded(Command::new(&git).arg("--version")));
    let version = version
        .trim_end()
        .strip_prefix("git version ")
        .expect("Git prints its version");
    let state = StateHome::new("devops-git");
    let instance = Instance::start_with(
        BIN,
        &["--devops-origin", "https://localhost:0"],
        &[state.variable()],
    );
    let root = tls_client::export_root_file(BIN, &state);
    let settings = [
        ("DEVOPS_ORIGIN", instance.endpoint("devOps")),
        ("DEVOPS_ROOT", root.to_str().expect("a UTF-8 path")),
        ("DEVOPS_GIT", git.to_str().expect("a UTF-8 path")),
        ("DEVOPS_GIT_VERSION", version),
    ];

    let listed = text(&succeeded(Command::new(&driver).arg("--list")));
    let scenarios: Vec<_> = listed.lines().collect();
    assert!(!scenarios.is_empty(), "the driver lists no scenario");
    let failures: Vec<_> = scenarios
        .iter()
        .filter_map(|name| failure(&driver, name, &settings))
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} scenarios failed with Git {version}:\n{}",
        failures.len(),
        scenarios.len(),
        failures.join("\n")
    );
}
