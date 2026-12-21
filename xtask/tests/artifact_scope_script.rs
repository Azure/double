//! Tests for `xtask/ci/artifact-scope.sh`.
//!
//! Each test makes a repository of two commits, as the merge commit of a pull request has its
//! base for first parent, and runs the script in it with the event the workflow would give.
#[path = "support/scratch.rs"]
mod scratch;
use scratch::Scratch;

use std::fs;
use std::path::Path;
use std::process::Command;

const SCRIPT: &str = "xtask/ci/artifact-scope.sh";

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(repository)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

/// Commits `changed` files over a base commit and returns the script's answer for `event`.
fn answer(name: &str, event: &str, changed: &[&str]) -> String {
    let scratch = Scratch::new("artifact-scope-script", name);
    let repository = scratch.path("repository");
    fs::create_dir(&repository).expect("the repository folder is created");
    git(&repository, &["init", "--quiet"]);
    fs::write(repository.join("base.txt"), "base").expect("the base file is written");
    fs::write(repository.join("LICENSE.TXT"), "license").expect("the license is written");
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "--quiet", "-m", "base"]);
    for path in changed {
        if let Some(target) = path.strip_prefix("rename LICENSE.TXT to ") {
            git(&repository, &["mv", "LICENSE.TXT", target]);
            continue;
        }
        let file = repository.join(path);
        fs::create_dir_all(file.parent().expect("a path has a folder")).expect("folder");
        fs::write(file, "changed").expect("the changed file is written");
    }
    git(&repository, &["add", "."]);
    git(
        &repository,
        &["commit", "--quiet", "--allow-empty", "-m", "change"],
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace");
    let output = Command::new("bash")
        .current_dir(&repository)
        .arg(root.join(SCRIPT))
        .arg(event)
        .output()
        .expect("bash runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn a_pull_request_that_changes_only_documentation_leaves_the_artifacts_alone() {
    let changed = [
        "docs/design/principles.md",
        "README.md",
        "crates/a/NOTES.md",
    ];
    assert_eq!(answer("docs", "pull_request", &changed), "run=false");
}

#[test]
fn a_pull_request_that_changes_any_other_file_builds_the_artifacts() {
    for (name, other) in [
        ("code", "crates/azure-double/src/lib.rs"),
        ("lock", "Cargo.lock"),
        ("workflow", ".github/workflows/ci.yml"),
        ("image", "xtask/ci/azure-linux-image"),
        ("docs-lookalike", "docsx/readme.txt"),
        ("license", "LICENSE.TXT"),
        (
            "renamed-into-docs",
            "rename LICENSE.TXT to docs/license.txt",
        ),
        ("renamed-to-markdown", "rename LICENSE.TXT to LICENSE.md"),
    ] {
        let answer = answer(name, "pull_request", &["docs/a.md", other]);
        assert_eq!(answer, "run=true", "{other}");
    }
}

#[test]
fn a_pull_request_that_lists_no_file_builds_the_artifacts() {
    assert_eq!(answer("empty", "pull_request", &[]), "run=true");
}

#[test]
fn every_other_event_builds_the_artifacts_even_for_documentation() {
    assert_eq!(answer("push", "push", &["docs/a.md"]), "run=true");
}
