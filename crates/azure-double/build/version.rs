//! Chooses the version that a build of `azure-double` reports. The build script includes this file
//! to choose the version that `azure-double --version` and `/api/status` report, and `cargo xtask`
//! includes it to choose the version that names the installer, the archives, and the image, so
//! both read one rule. The file reads no environment and runs no command: each caller passes what
//! it found.
//!
//! The rule, in order:
//!
//! 1. `AZURE_DOUBLE_VERSION`, when set and not empty, is the version. It must be the manifest's
//!    version, or a development version of it, so it can't give a build another version's number.
//! 2. A manifest version with a pre-release, such as `0.1.0-next.3`, is a stamped build, and keeps
//!    that exact version.
//! 3. Without a Git commit, the version is the manifest's with `-dev`, such as `0.1.0-dev`.
//! 4. A clean working tree whose commit has the tag `v<manifest version>` is that release.
//! 5. Any other commit is `<manifest version>-dev+<first 12 hex digits of the commit>`, with
//!    `.dirty` after them when tracked files differ from the commit.

/// The environment variable that sets the version of a build.
pub const VARIABLE: &str = "AZURE_DOUBLE_VERSION";

/// How many hex digits of the commit a development version holds. A fixed length gives a commit
/// the same version in every clone, however many objects the clone has.
pub const COMMIT_DIGITS: usize = 12;

/// What Git reports about the working tree a build reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// The full hex name of the checked-out commit.
    pub id: String,
    /// Whether a tracked file differs from the commit.
    pub dirty: bool,
    /// Whether the tag `v<manifest version>` points at the commit.
    pub tagged: bool,
}

/// The version of a build of the manifest version `manifest`, with `overridden`, the value of
/// [`VARIABLE`], and `commit`, what Git reports, or `None` when the build has no Git commit.
///
/// # Errors
///
/// Returns an error when `overridden` isn't the manifest's version or a development version of
/// it, or when `commit` doesn't name a commit.
pub fn identity(
    manifest: &str,
    overridden: Option<&str>,
    commit: Option<&Commit>,
) -> Result<String, String> {
    if let Some(version) = overridden.filter(|version| !version.is_empty()) {
        return if accepted(manifest, version) {
            Ok(version.to_owned())
        } else {
            Err(format!(
                "{VARIABLE} is {version:?}, which isn't the version {manifest} that \
                 crates/azure-double/Cargo.toml sets or a development version of it, such as \
                 {manifest}-dev. Unset it, or set it to {manifest}."
            ))
        };
    }
    if is_stamped(manifest) {
        return Ok(manifest.to_owned());
    }
    let Some(commit) = commit else {
        return Ok(format!("{manifest}-dev"));
    };
    let Some(short) = commit
        .id
        .get(..COMMIT_DIGITS)
        .filter(|short| short.bytes().all(|byte| byte.is_ascii_hexdigit()))
    else {
        return Err(format!("{:?} is not the name of a Git commit", commit.id));
    };
    if commit.tagged && !commit.dirty {
        return Ok(manifest.to_owned());
    }
    let dirty = if commit.dirty { ".dirty" } else { "" };
    Ok(format!(
        "{manifest}-dev+{}{dirty}",
        short.to_ascii_lowercase()
    ))
}

/// Whether the manifest version has a pre-release or build metadata, as the release workflow's
/// version change gives it, so the version is exact.
fn is_stamped(manifest: &str) -> bool {
    manifest.contains(['-', '+'])
}

/// Whether `version` may be the version of a build whose manifest version is `manifest`: the
/// manifest's version itself, or, while the manifest isn't stamped, `<manifest>-dev`, optionally
/// with build metadata of dot-separated letters, digits, and hyphens.
fn accepted(manifest: &str, version: &str) -> bool {
    if version == manifest {
        return true;
    }
    if is_stamped(manifest) {
        return false;
    }
    let Some(rest) = version
        .strip_prefix(manifest)
        .and_then(|rest| rest.strip_prefix("-dev"))
    else {
        return false;
    };
    rest.is_empty()
        || rest.strip_prefix('+').is_some_and(|metadata| {
            metadata.split('.').all(|identifier| {
                !identifier.is_empty()
                    && identifier
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        })
}
