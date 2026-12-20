//! The version a build of `azure-double` names itself with, as `cargo xtask version` prints it.
//! `cargo xtask package` builds the executable with it, and `cargo xtask image` and
//! `cargo xtask artifact-check` name and check the files with it, so `azure-double --version`,
//! `/api/status`, and the file names agree.
//!
//! Only a build that a release stamped, or a commit tagged with its release, names an exact
//! version. Any other commit has a version that is visibly not a release, and the same one in
//! every clone of the commit, so a local build and a CI build of it agree. The
//! [docs](../../docs/xtask.md#cargo-xtask-version) list each form.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask version [--release] [<root>]";
/// How many hexadecimal digits of the commit the version names. A fixed length, rather than Git's
/// shortest unique one, which depends on how many objects a clone holds, keeps the version the
/// same in every clone.
const COMMIT_DIGITS: usize = 12;

/// The version of a build of `manifest`, the version in the package's manifest, from the
/// checkout at `root`. With `release`, it's `manifest` as it is, without reading Git: the release
/// workflow builds a stable release before its tag exists.
///
/// # Errors
///
/// Returns an error when `root` is a Git checkout whose working tree Git can't read.
pub fn identity(root: &Path, manifest: &str, release: bool) -> Result<String, Box<dyn Error>> {
    if release {
        return Ok(manifest.to_owned());
    }
    let stamped = manifest.contains('-');
    let Some(commit) = head(root) else {
        return Ok(if stamped {
            manifest.to_owned()
        } else {
            format!("{manifest}-dev")
        });
    };
    let short = &commit[..COMMIT_DIGITS];
    let exact = stamped || tagged(root, manifest)?;
    Ok(match (exact, dirty(root)?) {
        (true, false) => manifest.to_owned(),
        (true, true) => format!("{manifest}+{short}.dirty"),
        (false, false) => format!("{manifest}-dev+{short}"),
        (false, true) => format!("{manifest}-dev+{short}.dirty"),
    })
}

/// A Git command in `root` that reads only the repository whose working tree is `root`, never
/// one around it, whoever owns the files, as in a container that copied the checkout.
fn git(root: &Path, args: &[&str]) -> io::Result<Output> {
    let mut command = Command::new("git");
    command
        .args(["-c", "safe.directory=*", "--no-optional-locks"])
        .args(args)
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null());
    if let Some(parent) = root.parent() {
        command.env("GIT_CEILING_DIRECTORIES", parent);
    }
    command.output()
}

/// The full commit ID of `HEAD`, or `None` when Git isn't installed, `root` isn't the working
/// tree of a repository, or the repository has no commit.
fn head(root: &Path) -> Option<String> {
    let output = git(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).ok()?;
    let commit = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success()
        && commit.len() >= COMMIT_DIGITS
        && commit.bytes().all(|byte| byte.is_ascii_hexdigit()))
    .then_some(commit)
}

/// Whether `HEAD` carries the release tag `v<manifest>`.
fn tagged(root: &Path, manifest: &str) -> Result<bool, Box<dyn Error>> {
    let tag = format!("v{manifest}");
    let output = git(root, &["tag", "--points-at", "HEAD", "--list", &tag])?;
    let tags = crate::succeeded(output, "git tag --points-at HEAD")?;
    Ok(tags.lines().any(|line| line == tag))
}

/// Whether a tracked file differs from `HEAD`, in the index or the working tree. A file Git
/// doesn't track, such as a build output, doesn't change the build's version.
fn dirty(root: &Path) -> Result<bool, Box<dyn Error>> {
    let output = git(root, &["status", "--porcelain", "--untracked-files=no"])?;
    Ok(!crate::succeeded(output, "git status")?.is_empty())
}

/// The version in the `azure-double` package's manifest under `root`.
fn manifest_version(root: &Path) -> Result<String, Box<dyn Error>> {
    let path = root.join("crates/azure-double/Cargo.toml");
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let manifest: toml::Table = toml::from_str(&text)?;
    manifest
        .get("package")
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{} has no package version", path.display()).into())
}

/// Prints the version of a build of this workspace, or of the one at the given root.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, the manifest can't be read, or Git can't
/// read the working tree.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let (mut release, mut root) = (false, None);
    for arg in args {
        if arg == "--release" && !release {
            release = true;
        } else if root.is_none() && !arg.to_string_lossy().starts_with('-') {
            root = Some(PathBuf::from(arg));
        } else {
            return Err(USAGE.into());
        }
    }
    let root = std::path::absolute(root.unwrap_or_else(|| workspace_root().to_path_buf()))?;
    let version = identity(&root, &manifest_version(&root)?, release)?;
    writeln!(io::stdout().lock(), "{version}")?;
    Ok(())
}
