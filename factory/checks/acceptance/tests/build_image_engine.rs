//! Run the acceptance check with `--build-image` on a real Podman engine, against this worktree.
//!
//! The run provisions the build image from the local toolchain image that
//! `DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE` names and runs both of the check's cargo commands in it:
//! the engine's `cargo xtask run` and the specification pack validator. It downloads no
//! toolchain, so it can't run on a machine without that image. A second test runs the check three
//! times for one reuse scope, in a worktree of its own whose source it changes before the last. On
//! a host whose `SELinux` denies the harness the engine socket, set
//! `DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS=1`.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

use serde_json::Value;

#[expect(
    dead_code,
    reason = "the test uses only the run ID, name, and ownership helpers"
)]
#[path = "../../../../xtask/src/run/ownership.rs"]
mod ownership;

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";
const LABEL: &str = "org.azure.double.acceptance";
const TOOLCHAIN_IMAGE: &str = "DOUBLE_ACCEPTANCE_TOOLCHAIN_IMAGE";
/// What the source the third scoped check compiles prints when it runs.
const MARK: &str = "the changed source ran";
/// What a check that passed with its scope's volume prints before the name of the empty volume it
/// runs again in.
const AGAIN: &str = "the check passed with the scope's volume, so it runs again in ";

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

/// A volume that carries the cleanup label of another run, as a concurrent run's would. Its run
/// ID and name come from the helpers the check and the run harness use, so decoys of tests that
/// share an engine, even from processes in different PID namespaces, never share a name.
struct Decoy {
    id: String,
    name: String,
}

impl Decoy {
    fn new() -> Self {
        let id = ownership::run_id(&root());
        let name = ownership::resource_name(&id, "volume", "decoy").expect("a valid role");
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

    /// Removes the volume once the engine reports it carries this decoy's own label.
    fn remove(&self) -> Result<(), String> {
        if !ownership::owned("podman", LABEL, &self.id, "volume", &self.name)? {
            return Err(format!("the decoy volume {} is gone", self.name));
        }
        let output = Command::new("podman")
            .args(["volume", "rm", &self.name])
            .output()
            .map_err(|e| format!("podman: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!("podman volume rm {}: {output:?}", self.name))
        }
    }
}

impl Drop for Decoy {
    /// Removes the decoy, and fails the test when it can't. While the test is already failing,
    /// the removal failure goes to standard error, since a second panic would abort.
    fn drop(&mut self) {
        if let Err(e) = self.remove() {
            assert!(thread::panicking(), "{e}");
            let _ = writeln!(io::stderr(), "{e}");
        }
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
    // Two other runs' resources, as two concurrent tests on one engine would create, stay on
    // the engine throughout, so the leftover check must count only this run's.
    let decoys = [Decoy::new(), Decoy::new()];
    let labels = env::var_os("DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS")
        .is_some_and(|value| value == "1")
        .then_some("--disable-selinux-labels");
    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION")
        .current_dir(root())
        .env(TOOLCHAIN_IMAGE, &toolchain)
        .env_remove("DOUBLE_ACCEPTANCE_HOST_CARGO")
        .env_remove("DOUBLE_BUILD_CACHE_SCOPE")
        .args(["--build-image", "--image", IMAGE, "--suite"])
        .arg(fixtures.join("pass.toml"))
        .args(["--report", "-"])
        .args(labels)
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
    for decoy in &decoys {
        assert_eq!(
            labelled(&["volume", "ls"], &decoy.id, "{{.Name}}"),
            std::slice::from_ref(&decoy.name),
            "the other run's volume"
        );
    }
}

/// Runs `command` and returns what it printed, after asserting that it succeeded.
fn ran(command: &mut Command) -> String {
    let output = command.output().expect("the command runs");
    assert!(output.status.success(), "{command:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A worktree of this repository's `HEAD` at a path of its own, and the reuse scope its checks
/// use. Dropping it removes the worktree and the scope's volumes.
struct Scoped {
    dir: PathBuf,
    scope: String,
}

impl Scoped {
    fn new() -> Self {
        let id = ownership::run_id(Path::new(env!("CARGO_MANIFEST_DIR")));
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("scoped-{id}"));
        ran(Command::new("git")
            .current_dir(root())
            .args(["worktree", "add", "--detach"])
            .arg(&dir));
        Self {
            dir,
            scope: format!("t{}", &id[id.len() - 12..]),
        }
    }

    /// Runs the check in the worktree for the scope.
    fn check(&self, toolchain: &str) -> Output {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        #[expect(
            clippy::disallowed_methods,
            reason = "the test reads the setting that the machine provides"
        )]
        let labels = env::var_os("DOUBLE_ACCEPTANCE_DISABLE_SELINUX_LABELS")
            .is_some_and(|value| value == "1")
            .then_some("--disable-selinux-labels");
        Command::new(env!("CARGO_BIN_EXE_acceptance"))
            .current_dir(&self.dir)
            .env(TOOLCHAIN_IMAGE, toolchain)
            .env_remove("DOUBLE_ACCEPTANCE_HOST_CARGO")
            .env("DOUBLE_BUILD_CACHE_SCOPE", &self.scope)
            .args(["--build-image", "--image", IMAGE, "--suite"])
            .arg(fixtures.join("pass.toml"))
            .args(["--report", "-"])
            .args(labels)
            .output()
            .expect("the check runs")
    }

    /// The scope's volumes.
    fn volumes(&self) -> Vec<String> {
        labelled(
            &["volume", "ls"],
            &format!("scope-{}", self.scope),
            "{{.Name}}",
        )
    }
}

impl Drop for Scoped {
    fn drop(&mut self) {
        for volume in self.volumes() {
            let _ = Command::new("podman")
                .args(["volume", "rm", "--force", &volume])
                .output();
        }
        let _ = Command::new("git")
            .current_dir(root())
            .args(["worktree", "remove", "--force"])
            .arg(&self.dir)
            .output();
    }
}

/// The time the engine gives each file in the volume `volume` that matches `pattern`, in
/// seconds, with the file's name, one to a line.
fn built(volume: &str, toolchain: &str, pattern: &str) -> String {
    let find = format!("stat -c '%Y %n' /built/{pattern} | sort");
    ran(Command::new("podman")
        .args(["run", "--rm", "--pull=never", "--network", "none"])
        .args(["--volume", &format!("{volume}:/built:ro"), toolchain])
        .args(["sh", "-c", &find]))
}

/// Asserts that `check` passed, ran again in an empty volume of its own, reported only that second
/// run, and removed the volume.
fn passed_from_an_empty_volume(check: &Output) {
    let stderr = String::from_utf8_lossy(&check.stderr);
    assert!(check.status.success(), "{stderr}");
    let (_, rest) = stderr.split_once(AGAIN).expect(&stderr);
    let (own, _) = rest.split_once(',').expect(&stderr);
    let runs: Vec<&str> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("Run ID: "))
        .collect();
    assert_eq!(runs.len(), 2, "{stderr}");
    let report: Value = serde_json::from_slice(&check.stdout).expect("one report");
    assert_eq!(report["run"], runs[1], "{stderr}");
    let log = report["provision_log"].as_str().expect("the log's path");
    let log = fs::read_to_string(log).expect("the provisioning log reads");
    assert!(
        log.contains(&format!("cleanup: removed the volume {own}")),
        "{log}"
    );
}

/// Three checks of one reuse scope on a real engine. The first creates the scope's volume and the
/// second reuses it. Both pass, run again in an empty volume of their own, which they remove, and
/// report only that run. Then a source file of the `xtask` crate changes so that the
/// task fails, and the file gets a time older than everything the first check built, which Cargo
/// would take for a file that didn't change. The third check reuses the volume, so the user `dev`
/// can write a reused volume, leaves a dependency's artifact as the first check built it, and runs
/// the changed source: it fails with the changed file's message.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads the toolchain image that the machine provides"
)]
fn a_scope_reuses_dependencies_and_compiles_the_source_it_has() {
    let toolchain = env::var(TOOLCHAIN_IMAGE).unwrap_or_else(|_| {
        panic!("{TOOLCHAIN_IMAGE} must name a local image built from .devcontainer/Containerfile")
    });
    let scoped = Scoped::new();
    let first = scoped.check(&toolchain);
    passed_from_an_empty_volume(&first);
    let stderr = String::from_utf8_lossy(&first.stderr);
    let volumes = scoped.volumes();
    assert_eq!(volumes.len(), 1, "{stderr}");
    let volume = &volumes[0];
    let created = format!("Build cache volume: {volume}, created for the reuse scope");
    assert!(stderr.contains(&created), "{stderr}");
    let dependency = "debug/build/serde_json/*/out/libserde_json-*.rlib";
    let before = built(volume, &toolchain, dependency);
    assert!(before.contains("libserde_json-"), "{before}");

    let second = scoped.check(&toolchain);
    passed_from_an_empty_volume(&second);
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert_eq!(scoped.volumes(), volumes, "{stderr}");

    let main = scoped.dir.join("xtask/src/main.rs");
    let text = fs::read_to_string(&main).unwrap();
    let entry = "fn main() -> ExitCode {\n";
    assert_eq!(text.matches(entry).count(), 1, "xtask's entry point moved");
    let changed = format!("{entry}    assert!(env::args_os().count() == 0, \"{MARK}\");\n");
    fs::write(&main, text.replace(entry, &changed)).unwrap();
    ran(Command::new("touch")
        .args(["-t", "200101010000"])
        .arg(&main));

    let third = scoped.check(&toolchain);
    let stderr = String::from_utf8_lossy(&third.stderr);
    let reused = format!("Build cache volume: {volume}, reused for the reuse scope");
    for said in [
        reused.as_str(),
        MARK,
        "Build cache volume: removed the local crates' artifacts",
    ] {
        assert!(
            stderr.contains(said),
            "the third check didn't print {said:?}: {stderr}"
        );
    }
    assert!(!third.status.success(), "{stderr}");
    assert!(!stderr.contains(AGAIN), "{stderr}");
    assert_eq!(scoped.volumes(), volumes, "{stderr}");
    assert_eq!(built(volume, &toolchain, dependency), before, "{stderr}");
}
