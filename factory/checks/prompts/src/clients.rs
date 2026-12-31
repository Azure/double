//! From contract [`CLIENT_TESTS`] the build-the-fake check compiles each released-client test
//! program the service's acceptance suite holds, so one that doesn't compile is repaired in the
//! step that builds the fake. It compiles .NET programs as `cargo xtask acceptance-suite` does,
//! in the SDK image the suite's `Client.Containerfile` pins. It compiles no program in another
//! language and runs no test. A suite without a `Client.Containerfile` uses the Key Vault
//! suite's image.

use crate::dotnet::{DOTNET_SDK, dotnet_run, pinned_image};
use crate::late::git;
use crate::{Defect, defect};
use std::{fs, io::ErrorKind, path::Path, process::Stdio};

/// The contract from which the build-the-fake check compiles the client test programs.
pub(crate) const CLIENT_TESTS: u8 = 58;

/// The defect code of a test program that the check can't compile.
pub(crate) const CODE: &str = "client-tests-build-failed";

/// The directory that holds every acceptance suite.
const SUITES: &str = "tests/acceptance";

/// The suite whose Containerfile names the SDK image for a program whose suite has none: the
/// one whose .NET harness `cargo xtask acceptance-suite` compiles.
const DEFAULT_SUITE: &str = "tests/acceptance/key-vault";

/// A [`CODE`] defect for each .NET project that `commit` holds under [`SUITES`] in the paths
/// `patterns` gives the service, and that doesn't compile. Each compiles in a copy of the
/// committed files, so nothing uncommitted takes part.
pub(crate) fn build(root: &Path, commit: &str, patterns: &[String]) -> Vec<Defect> {
    compile(root, commit, patterns).unwrap_or_else(|error| vec![defect(CODE, error)])
}

fn compile(root: &Path, commit: &str, patterns: &[String]) -> Result<Vec<Defect>, String> {
    // `-z` gives each name as it is, where a listing by lines quotes some.
    let listing = git(
        root,
        &[
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            "--name-only",
            commit,
            "--",
            SUITES,
        ],
    )?;
    let listing = String::from_utf8_lossy(&listing);
    let projects: Vec<&str> = listing
        .split('\0')
        .filter(|file| {
            file.ends_with(".csproj")
                && patterns
                    .iter()
                    .any(|pattern| crate::registry::matches(pattern, file))
        })
        .collect();
    if projects.is_empty() {
        return Ok(Vec::new());
    }
    let scratch = crate::crates::temporary_directory("factory-client-tests")?;
    let copy = crate::crates::snapshot(&scratch.0, root, commit)?;
    Ok(projects
        .into_iter()
        .filter_map(|project| {
            program(&copy.0, project)
                .err()
                .map(|error| defect(CODE, format!("{project}: {error}")))
        })
        .collect())
}

/// Compiles the project at `project` in the files at `tree`, in the `Test` configuration: the
/// suites that compile code only there publish it, and a project without one still builds.
fn program(tree: &Path, project: &str) -> Result<(), String> {
    let (folder, file) = project.rsplit_once('/').unwrap_or(("", project));
    let (containerfile, sdk) = sdk(tree, folder)?;
    if !pinned(&sdk) {
        return Err(format!(
            "`{containerfile}` builds from `{sdk}`, which needs both a tag and an `@sha256:` \
             digest, so that one commit always compiles in one image"
        ));
    }
    let build = "dotnet build --no-restore -c Test \"./$2\"";
    let output = dotnet_run("podman", &sdk, tree, folder, Some(file), None, build)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run podman: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "`dotnet restore --locked-mode && {build}` failed on `{file}` with {}:\n{}",
        output.status,
        crate::operations::both(&output.stdout, &output.stderr)
    ))
}

/// The SDK image of the nearest `Client.Containerfile`, from `folder` up to the suite's own
/// folder, or of [`DEFAULT_SUITE`]'s for a suite that has none yet, with that Containerfile's
/// path. The nearest one there is decides: when it can't be read or names no literal .NET SDK
/// image, no other stands in for it. It finds a reference with no tag too, for [`pinned`] to
/// refuse.
fn sdk(tree: &Path, folder: &str) -> Result<(String, String), String> {
    let containerfile = Path::new(folder)
        .ancestors()
        .take_while(|folder| folder.starts_with(SUITES) && *folder != Path::new(SUITES))
        .chain([Path::new(DEFAULT_SUITE)])
        .map(|folder| format!("{}/Client.Containerfile", folder.display()))
        // A link to a missing file is there, so it doesn't count as missing.
        .find(|file| {
            !matches!(fs::symlink_metadata(tree.join(file)),
                Err(error) if error.kind() == ErrorKind::NotFound)
        })
        .ok_or_else(|| {
            format!(
                "no `Client.Containerfile` in its folder, a folder above it in its suite, or \
                 {DEFAULT_SUITE}"
            )
        })?;
    // A link, at the end of the path or along it, can lead out of the committed files.
    let file = tree.join(&containerfile);
    let regular = fs::symlink_metadata(&file).is_ok_and(|found| found.is_file())
        && matches!(
            (fs::canonicalize(tree), fs::canonicalize(&file)),
            (Ok(tree), Ok(found)) if found == tree.join(&containerfile)
        );
    if !regular {
        return Err(format!(
            "`{containerfile}` must be a regular file, with no link in its path"
        ));
    }
    let text = fs::read_to_string(file)
        .map_err(|error| format!("cannot read `{containerfile}`: {error}"))?;
    let image = pinned_image(&text, DOTNET_SDK.trim_end_matches(':'))
        .filter(|image| !image.contains('$'))
        .ok_or_else(|| {
            format!("`{containerfile}` names no literal .NET SDK image in a `FROM` instruction")
        })?;
    Ok((containerfile, image))
}

/// Whether `image` has both a tag and a digest.
fn pinned(image: &str) -> bool {
    image.split_once("@sha256:").is_some_and(|(name, digest)| {
        name.rsplit('/')
            .next()
            .and_then(|last| last.split_once(':'))
            .is_some_and(|(_, tag)| !tag.is_empty())
            && digest.len() == 64
            && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}
