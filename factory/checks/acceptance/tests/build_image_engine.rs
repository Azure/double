//! Run the acceptance check with `--build-image` on a real Podman engine, against this worktree.
//!
//! The run provisions the build image from the local toolchain image that
//! `DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE` names and runs both of the check's cargo commands in it:
//! the engine's `cargo xtask run` and the specification pack validator. It downloads no
//! toolchain, so it can't run on a machine without that image.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";
const LABEL: &str = "org.azure.double.acceptance";
const TOOLCHAIN_IMAGE: &str = "DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the check lives at factory/checks/acceptance")
        .to_owned()
}

/// The names of the engine's `kind` resources that carry the cleanup label of the run `id`, so a
/// concurrent run on the same engine doesn't count.
fn labelled(kind: &[&str], id: &str, format: &str) -> Vec<String> {
    let output = Command::new("podman")
        .args(kind)
        .args([
            "--filter",
            &format!("label={LABEL}={id}"),
            "--format",
            format,
        ])
        .output()
        .expect("podman runs");
    assert!(output.status.success(), "{kind:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A volume that carries the cleanup label of another run, as a concurrent run's would, removed
/// when dropped.
struct Decoy {
    id: String,
    name: String,
}

impl Decoy {
    fn new() -> Self {
        let id = format!("decoy-{}", std::process::id());
        let name = format!("double-{id}-acceptance-target");
        let output = Command::new("podman")
            .args([
                "volume",
                "create",
                "--label",
                &format!("{LABEL}={id}"),
                &name,
            ])
            .output()
            .expect("podman runs");
        assert!(output.status.success(), "{output:?}");
        Self { id, name }
    }
}

impl Drop for Decoy {
    fn drop(&mut self) {
        let _ = Command::new("podman")
            .args(["volume", "rm", "--force", &self.name])
            .output();
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads the toolchain image that the machine provides"
)]
fn both_cargo_commands_run_in_the_build_image() {
    let toolchain = env::var(TOOLCHAIN_IMAGE).unwrap_or_else(|_| {
        panic!(
            "{TOOLCHAIN_IMAGE} must name a local image built from .devcontainer/Containerfile; \
             the CI runtime job builds one"
        )
    });
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    // Another run's resource stays on the engine throughout, so the leftover check must count
    // only this run's.
    let decoy = Decoy::new();
    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .current_dir(root())
        .env(TOOLCHAIN_IMAGE, &toolchain)
        .env_remove("DOUBLE_ACCEPTANCE_HOST_CARGO")
        .args(["--build-image", "--image", IMAGE, "--suite"])
        .arg(fixtures.join("pass.toml"))
        .args(["--report", "-"])
        .output()
        .expect("the check runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let report: Value = serde_json::from_slice(&output.stdout).expect("the report is JSON");
    for count in ["failed", "errors", "missing"] {
        assert_eq!(report[count], 0, "{count}: {report}");
    }
    assert!(
        report["scenarios"]
            .as_array()
            .is_some_and(|s| !s.is_empty()),
        "{report}"
    );
    let id = stderr
        .lines()
        .find_map(|line| line.strip_prefix("Build image run ID: "))
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| panic!("the check printed no run ID: {stderr}"));
    let left = [
        labelled(&["ps", "--all"], id, "{{.Names}}"),
        labelled(&["images"], id, "{{.Repository}}:{{.Tag}}"),
        labelled(&["volume", "ls"], id, "{{.Name}}"),
    ]
    .concat();
    assert!(left.is_empty(), "the run left {left:?}");
    assert_eq!(
        labelled(&["volume", "ls"], &decoy.id, "{{.Name}}"),
        std::slice::from_ref(&decoy.name),
        "the other run's volume"
    );
}
