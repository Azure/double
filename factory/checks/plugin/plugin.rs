//! Check the factory manifest and install the plugin in isolated Copilot profiles.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    env::current_dir()
        .expect("cannot resolve the test directory")
        .ancestors()
        .nth(3)
        .expect("Cargo runs the plugin tests from factory/checks/plugin")
        .to_owned()
}

fn run(command: &mut Command) {
    let status = command.status().unwrap_or_else(|error| {
        panic!(
            "could not start {}: {error}",
            command.get_program().display()
        );
    });
    assert!(
        status.success(),
        "{} returned {status}",
        command.get_program().display()
    );
}

#[test]
fn plugin_manifest_valid() {
    run(Command::new("pwsh")
        .current_dir(root())
        .args(["-NoProfile", "-NonInteractive", "-Command", r"
          $ErrorActionPreference = 'Stop'
          $manifest = Get-Item -LiteralPath factory/plugin.json
          $schema = Get-Item -LiteralPath $env:AZURE_DOUBLE_PLUGIN_SCHEMA
          if ((Get-FileHash $schema).Hash -ne '0A4AAD95CE337878AD38802EBF0DAA3FDE76ABE3F65400C86BCBB1EC0B3AB883') {
            throw 'Unexpected Agent Plugins 1.0.0 schema digest.'
          }
          if (-not (Test-Json -LiteralPath $manifest -SchemaFile $schema)) { exit 1 }
        "]));
}

fn install(checkout: &Path, documented: bool) {
    for file in [".github/plugin/marketplace.json", "factory/plugin.json"] {
        assert!(checkout.join(file).is_file(), "missing {file}");
    }
    let image = env::var("AZURE_DOUBLE_PLUGIN_TEST_IMAGE")
        .expect("set AZURE_DOUBLE_PLUGIN_TEST_IMAGE to a local image containing pwsh and copilot");
    run(Command::new("podman")
        .current_dir(checkout)
        .args([
            "run",
            "--rm",
            "--pull=never",
            "--network=none",
            "--read-only",
            "--tmpfs",
            "/run/check:mode=1777",
            "--env",
            "HOME=/run/check/home",
            "--env",
            "COPILOT_HOME=/run/check/state",
            "--env",
            "COPILOT_CACHE_HOME=/run/check/cache",
            "--env",
            "COPILOT_OFFLINE=true",
            "--env",
            "COPILOT_AUTO_UPDATE=false",
            "--env",
            "POWERSHELL_TELEMETRY_OPTOUT=1",
            "--volume",
            "./.github/plugin:/checkout/.github/plugin:ro",
            "--volume",
            "./factory:/checkout/factory:ro",
            "--workdir",
            "/checkout",
            "--entrypoint",
            "pwsh",
            "--env",
            if documented {
                "DOCUMENTED=1"
            } else {
                "DOCUMENTED=0"
            },
        ])
        .arg(image)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("install.ps1"),
        ]));
}

#[test]
fn plugin_installs_isolated() {
    install(&root(), false);
}

struct Worktree(PathBuf);

impl Drop for Worktree {
    fn drop(&mut self) {
        let _ = Command::new("git")
            .current_dir(root())
            .args(["worktree", "remove"])
            .arg(&self.0)
            .status();
    }
}

#[test]
fn plugin_installs_from_documented_inputs() {
    let path = PathBuf::from(format!(".plugin-check-{}", std::process::id()));
    run(Command::new("git")
        .current_dir(root())
        .args(["-c", "core.hooksPath=", "worktree", "add", "--detach"])
        .arg(&path)
        .arg("HEAD"));
    let worktree = Worktree(path);
    let checkout = root().join(&worktree.0);
    fs::metadata(checkout.join("factory/README.md")).expect("missing factory/README.md in HEAD");
    install(&checkout, true);
}
