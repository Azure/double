//! Check the factory manifest and install the plugin in isolated Copilot profiles.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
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

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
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

struct Worktree {
    repo: PathBuf,
    path: PathBuf,
}

impl Worktree {
    #[expect(
        clippy::disallowed_methods,
        reason = "tooling reads its configuration from its own command line and environment"
    )]
    fn add(repo: &Path) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(".plugin-check-{}-{count}", std::process::id()));
        run(Command::new("git")
            .current_dir(repo)
            .args(["-c", "core.hooksPath=", "worktree", "add", "--detach"])
            .arg(&path)
            .arg("HEAD"));
        Self {
            repo: repo.to_owned(),
            path,
        }
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        let _ = Command::new("git")
            .current_dir(&self.repo)
            .args(["worktree", "remove", "--force"])
            .arg(&self.path)
            .status();
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=check",
            "-c",
            "user.email=check@example.com",
        ])
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath="])
        .args(args)
        .output()
        .expect("git starts");
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn documented_worktree_leaves_the_checkout_untouched() {
    let repo =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("worktree-{}", std::process::id()));
    fs::create_dir_all(&repo).expect("cannot create the stand-in checkout");
    git(&repo, &["init", "--quiet"]);
    fs::write(repo.join("file.txt"), "content\n").expect("cannot write a file");
    git(&repo, &["add", "file.txt"]);
    git(&repo, &["commit", "--quiet", "-m", "initial"]);

    let worktree = Worktree::add(&repo);
    let path = worktree.path.clone();
    let status = git(&repo, &["status", "--porcelain", "--untracked-files=all"]);
    let outside = !path.starts_with(&repo);
    let registered = git(&repo, &["worktree", "list", "--porcelain"])
        .matches("worktree ")
        .count();
    drop(worktree);
    let leftover = path.exists();
    let remaining = git(&repo, &["worktree", "list", "--porcelain"])
        .matches("worktree ")
        .count();
    fs::remove_dir_all(&repo).expect("cannot remove the stand-in checkout");

    assert_eq!(
        status, "",
        "the worktree leaves untracked files in the checkout"
    );
    assert!(
        outside,
        "the worktree is inside the checkout: {}",
        path.display()
    );
    assert_eq!(
        registered, 2,
        "the worktree is not registered while it exists"
    );
    assert!(!leftover, "the worktree directory outlives its guard");
    assert_eq!(
        remaining, 1,
        "the worktree stays registered after its guard drops"
    );
}

#[test]
fn plugin_installs_from_documented_inputs() {
    let worktree = Worktree::add(&root());
    fs::metadata(worktree.path.join("factory/README.md"))
        .expect("missing factory/README.md in HEAD");
    install(&worktree.path, true);
}
