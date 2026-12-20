//! `cargo xtask version` names a build of a checkout: the exact version only for a stamped or
//! tagged commit, or with `--release`, and otherwise a development version with the commit, the
//! same in every clone. The tests build small Git repositories with the package's manifest, so
//! each case starts from a known commit. They need `git` on `PATH`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const XTASK: &str = env!("CARGO_BIN_EXE_xtask");
const MANIFEST: &str = "crates/azure-double/Cargo.toml";

/// A directory owned by one test in one test process. Dropping it removes it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("xtask-version-tests")
            .join(format!("{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("the scratch directory is created");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn succeeded(output: &Output, what: &str) -> String {
    assert!(
        output.status.success(),
        "{what} failed with {}:\n{}{}",
        output.status,
        text(&output.stdout),
        text(&output.stderr)
    );
    text(&output.stdout)
}

/// Runs Git in `dir` with a fixed author and no configuration from this machine.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .output()
        .expect("git starts; put it on PATH");
    succeeded(&output, &format!("git {}", args.join(" ")))
}

/// Writes the package's manifest with `version` into `root`.
fn write_manifest(root: &Path, version: &str) {
    let path = root.join(MANIFEST);
    fs::create_dir_all(path.parent().expect("a parent")).expect("the crate directory");
    fs::write(
        path,
        format!("[package]\nname = \"azure-double\"\nversion = \"{version}\"\n"),
    )
    .expect("the manifest is written");
}

/// A repository in `root` with one commit of the manifest with `version`. Returns the first 12
/// digits of the commit.
fn repository(root: &Path, version: &str) -> String {
    fs::create_dir_all(root).expect("the repository directory");
    write_manifest(root, version);
    git(root, &["init", "--quiet", "--initial-branch=main"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "--message", "Build"]);
    git(root, &["rev-parse", "HEAD"])[..12].to_owned()
}

/// The version that `cargo xtask version` prints for the checkout at `root`, with `args` first.
fn version(root: &Path, args: &[&str]) -> String {
    let output = Command::new(XTASK)
        .arg("version")
        .args(args)
        .arg(root)
        .output()
        .expect("xtask starts");
    succeeded(&output, "version").trim_end().to_owned()
}

#[test]
fn a_clean_commit_is_a_development_build_of_that_commit() {
    let scratch = Scratch::new("clean");
    let commit = repository(&scratch.0, "0.1.0");

    assert_eq!(version(&scratch.0, &[]), format!("0.1.0-dev+{commit}"));
    // A file Git doesn't track, such as a build output, leaves the tree clean.
    fs::write(scratch.0.join("untracked.txt"), "output").expect("the file is written");
    assert_eq!(version(&scratch.0, &[]), format!("0.1.0-dev+{commit}"));
}

#[test]
fn a_tracked_change_marks_the_build_dirty() {
    let scratch = Scratch::new("dirty");
    let commit = repository(&scratch.0, "0.1.0");
    fs::write(scratch.0.join("README.md"), "staged").expect("the file is written");
    git(&scratch.0, &["add", "README.md"]);

    assert_eq!(
        version(&scratch.0, &[]),
        format!("0.1.0-dev+{commit}.dirty")
    );
    git(&scratch.0, &["commit", "--quiet", "--message", "Readme"]);
    let next = git(&scratch.0, &["rev-parse", "HEAD"])[..12].to_owned();
    fs::write(scratch.0.join("README.md"), "edited").expect("the file is edited");
    assert_eq!(version(&scratch.0, &[]), format!("0.1.0-dev+{next}.dirty"));
}

#[test]
fn a_tree_without_git_is_a_development_build_without_a_commit() {
    let scratch = Scratch::new("no-git");
    write_manifest(&scratch.0, "0.1.0");

    // The scratch directory is inside this repository's target directory, so the task reads
    // only the given tree and never a repository around it.
    assert_eq!(version(&scratch.0, &[]), "0.1.0-dev");
    write_manifest(&scratch.0, "0.1.0-next.3");
    assert_eq!(version(&scratch.0, &[]), "0.1.0-next.3");
}

#[test]
fn a_stamped_build_keeps_its_version_and_marks_a_change() {
    let scratch = Scratch::new("stamped");
    let commit = repository(&scratch.0, "0.1.0-next.3");

    assert_eq!(version(&scratch.0, &[]), "0.1.0-next.3");
    fs::write(scratch.0.join("README.md"), "edited").expect("the file is written");
    git(&scratch.0, &["add", "README.md"]);
    assert_eq!(
        version(&scratch.0, &[]),
        format!("0.1.0-next.3+{commit}.dirty")
    );
}

#[test]
fn a_commit_tagged_with_its_release_keeps_its_version() {
    let scratch = Scratch::new("tagged");
    repository(&scratch.0, "0.1.0");
    git(&scratch.0, &["tag", "--annotate", "--message", "v0.1.0", "v0.1.0"]);

    assert_eq!(version(&scratch.0, &[]), "0.1.0");
}

#[test]
fn a_release_build_has_the_manifest_version_whatever_the_tree() {
    let scratch = Scratch::new("release");
    repository(&scratch.0, "0.1.0");
    fs::write(scratch.0.join("README.md"), "staged").expect("the file is written");
    git(&scratch.0, &["add", "README.md"]);

    assert_eq!(version(&scratch.0, &["--release"]), "0.1.0");
    let bare = Scratch::new("release-no-git");
    write_manifest(&bare.0, "0.1.0");
    assert_eq!(version(&bare.0, &["--release"]), "0.1.0");
}

/// CI checks out one commit with no history, while a developer's clone has all of it. Both name
/// the commit the same way.
#[test]
fn a_shallow_clone_of_the_commit_has_the_same_version() {
    let scratch = Scratch::new("shallow");
    let origin = scratch.0.join("origin");
    let commit = repository(&origin, "0.1.0");
    fs::write(origin.join("README.md"), "next").expect("the file is written");
    git(&origin, &["add", "README.md"]);
    git(&origin, &["commit", "--quiet", "--message", "Next"]);
    let head = git(&origin, &["rev-parse", "HEAD"])[..12].to_owned();
    assert_ne!(head, commit);
    let url = format!("file://{}", origin.display());
    git(
        &scratch.0,
        &["clone", "--quiet", "--depth", "1", &url, "shallow"],
    );

    assert_eq!(
        version(&scratch.0.join("shallow"), &[]),
        version(&origin, &[])
    );
    assert_eq!(version(&origin, &[]), format!("0.1.0-dev+{head}"));
}

#[test]
fn rejects_an_unknown_option() {
    let output = Command::new(XTASK)
        .args(["version", "--short"])
        .output()
        .expect("xtask starts");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "Usage: cargo xtask version [--release] [<root>]\n"
    );
}
