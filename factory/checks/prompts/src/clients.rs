//! From contract [`CLIENT_TESTS`] the build-the-fake check compiles each released-client test
//! program the service's acceptance suite holds, so one that doesn't compile is repaired in the
//! step that builds the fake. It compiles .NET programs as `cargo xtask acceptance-suite` does,
//! in the SDK image the suite's `Client.Containerfile` pins. It compiles no program in another
//! language and runs no test. A suite without a `Client.Containerfile` uses the Key Vault
//! suite's image.

use crate::dotnet::{DOTNET_SDK, dotnet_run, pinned_image};
use crate::late::git;
use crate::operations::{UNPROVISIONED, both};
use crate::{Defect, defect};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::Path,
    process::{Output, Stdio},
};

/// The contract from which the build-the-fake check compiles the client test programs.
pub(crate) const CLIENT_TESTS: u8 = 58;

/// The defect code of a test program that the check can't compile.
pub(crate) const CODE: &str = "client-tests-build-failed";

/// The directory that holds every acceptance suite.
const SUITES: &str = "tests/acceptance";

/// The suite whose Containerfile names the SDK image for a program whose suite has none: the
/// one whose .NET harness `cargo xtask acceptance-suite` compiles.
const DEFAULT_SUITE: &str = "tests/acceptance/key-vault";

/// Findings for .NET projects that `commit` holds under [`SUITES`] in the paths `patterns` gives
/// the service. Each compiles in a copy of the committed files, so nothing uncommitted takes part.
pub(crate) fn build(root: &Path, commit: &str, patterns: &[String]) -> Vec<Defect> {
    compile(root, commit, patterns).unwrap_or_else(|error| vec![defect(CODE, error)])
}

/// The commit's entries under [`SUITES`], folders too: each path's mode and object.
type Entries<'a> = BTreeMap<&'a str, (&'a str, &'a str)>;

/// The mode of a folder's entry.
const FOLDER: &str = "040000";

fn compile(root: &Path, commit: &str, patterns: &[String]) -> Result<Vec<Defect>, String> {
    // `-z` gives each name as it is, where a listing by lines quotes some.
    let listing = git(
        root,
        &[
            "ls-tree",
            "-r",
            "-t",
            "-z",
            "--full-tree",
            commit,
            "--",
            SUITES,
        ],
    )?;
    let listing = String::from_utf8_lossy(&listing);
    let entries: Entries<'_> = listing
        .split('\0')
        .filter_map(|entry| {
            let (object, path) = entry.split_once('\t')?;
            let mut words = object.split(' ');
            let mode = words.next()?;
            Some((path, (mode, words.nth(1)?)))
        })
        .collect();
    let projects: Vec<&str> = entries
        .iter()
        .filter(|(file, (mode, _))| {
            *mode != FOLDER
                && file.ends_with(".csproj")
                && patterns
                    .iter()
                    .any(|pattern| crate::registry::matches(pattern, file))
        })
        .map(|(file, _)| *file)
        .collect();
    if projects.is_empty() {
        return Ok(Vec::new());
    }
    let scratch = crate::crates::temporary_directory("factory-client-tests")?;
    let copy = crate::crates::snapshot(&scratch.0, root, commit)?;
    Ok(projects
        .into_iter()
        .filter_map(|project| program(root, &entries, &copy.0, project).err())
        .collect())
}

/// Separates build output from restore diagnostics, even when the build prints a `NuGet` error.
const BUILD_STARTED: &str = ".NET client build started.";

/// Compiles the project at `project` in the files at `tree`, in the `Test` configuration: the
/// suites that compile code only there publish it, and a project without one still builds.
fn program(root: &Path, entries: &Entries<'_>, tree: &Path, project: &str) -> Result<(), Defect> {
    let finding = |code, detail| defect(code, format!("{project}: {detail}"));
    let failed = |detail| finding(CODE, detail);
    let (folder, file) = project.rsplit_once('/').unwrap_or(("", project));
    let (containerfile, sdk) = sdk(root, entries, folder).map_err(failed)?;
    let build = "dotnet build --no-restore -c Test \"./$2\"";
    let script = format!("printf '\\n%s\\n' '{BUILD_STARTED}' && {build}");
    let output = dotnet_run("podman", &sdk, tree, folder, Some(file), None, &script)
        .map_err(|error| failed(format!("`{containerfile}`: {error}")))?
        .stdin(Stdio::null())
        .output()
        .map_err(|error| failed(format!("cannot run podman: {error}")))?;
    if output.status.success() {
        return Ok(());
    }
    let text = both(&output.stdout, &output.stderr);
    let code = if sdk_pull_failed(&output, &sdk) || package_feed_unavailable(&output) {
        UNPROVISIONED
    } else {
        CODE
    };
    Err(finding(
        code,
        format!(
            "`dotnet restore --locked-mode && {build}` failed on `{file}` with {}:\n{text}",
            output.status
        ),
    ))
}

/// Exit status Podman uses for its own errors.
const PODMAN_ENGINE_ERROR: i32 = 125;

/// The default registry for .NET SDK images.
const DEFAULT_SDK_REGISTRY: &str = "mcr.microsoft.com";

/// Podman's own error status is also used for failures unrelated to pulling the image. Require
/// its default registry connection diagnostic on standard error and no output from the SDK
/// container. Check the request URL too so a different registry endpoint can't qualify.
///
/// Go's `net.OpError` puts the destination before `: ` when a TCP dial reaches an address.
fn sdk_pull_failed(output: &Output, sdk: &str) -> bool {
    if output.status.code() != Some(PODMAN_ENGINE_ERROR)
        || !output.stdout.is_empty()
        || sdk.split('/').next() != Some(DEFAULT_SDK_REGISTRY)
    {
        return false;
    }
    let registry = DEFAULT_SDK_REGISTRY;
    let ping = format!(": pinging container registry {registry}: Get \"https://{registry}/v2/\": ");
    String::from_utf8_lossy(&output.stderr).lines().any(|line| {
        line.starts_with("Error: ")
            && line.contains("initializing source docker://")
            && line.split_once(&ping).is_some_and(|(_, cause)| {
                cause.starts_with("dial tcp:")
                    || cause.starts_with("net/http: TLS handshake timeout")
                    || cause
                        .strip_prefix("dial tcp ")
                        .and_then(|dial| dial.split_once(": "))
                        .is_some_and(|(address, _)| address.parse::<SocketAddr>().is_ok())
            })
    })
}

/// A failing restore that reports only that it can't load `NuGet`'s public service index.
fn package_feed_unavailable(output: &Output) -> bool {
    if output.status.code() != Some(1) {
        return false;
    }
    let stdout = public_feed_errors(&String::from_utf8_lossy(&output.stdout));
    let stderr = public_feed_errors(&String::from_utf8_lossy(&output.stderr));
    stdout.zip(stderr).is_some_and(|(out, err)| out || err)
}

/// Whether a stream reports a public feed error. An independent error or the build marker
/// rules out a public feed outage as the only failure.
fn public_feed_errors(text: &str) -> Option<bool> {
    let service_index =
        "Unable to load the service index for source https://api.nuget.org/v3/index.json";
    let mut unavailable = false;
    let mut public_project = None;
    for line in text.lines().map(str::trim) {
        if line == BUILD_STARTED || line.starts_with("error: ") || line.starts_with("Error: ") {
            return None;
        }
        let error = line
            .split_once(": error ")
            .or_else(|| line.strip_prefix("error ").map(|error| ("", error)));
        let Some((project, error)) = error else {
            public_project = None;
            continue;
        };
        let project = project.trim();
        let message = error.strip_prefix("NU1301: ")?;
        let detail = message.trim_start();
        if detail.strip_suffix('.').unwrap_or(detail) == service_index
            && project.starts_with("/build/")
            && project.ends_with(".csproj")
        {
            unavailable = true;
            public_project = Some(project);
        } else if public_project != Some(project) || !connection_detail(message) {
            return None;
        }
    }
    Some(unavailable)
}

/// `NuGet` can repeat the error code on indented lines of socket or TLS exception details.
fn connection_detail(message: &str) -> bool {
    let detail = message.trim_start();
    if detail == message {
        return false;
    }
    let detail = detail
        .strip_suffix(" (api.nuget.org:443)")
        .unwrap_or(detail);
    matches!(
        detail,
        "Connection refused"
            | "Connection timed out"
            | "Network is unreachable"
            | "Name or service not known"
            | "Temporary failure in name resolution"
            | "The SSL connection could not be established, see inner exception."
            | "Received an unexpected EOF or 0 bytes from the transport stream."
    )
}

/// The SDK image of the nearest `Client.Containerfile`, from `folder` up to the suite's own
/// folder, or of [`DEFAULT_SUITE`]'s for a suite that has none yet, with that Containerfile's
/// path. The commit decides what's there, never the files a checkout makes of it, which can
/// hold a link's target as a file. The nearest one is the only one read: when it isn't a
/// regular file, can't be read, or names no literal .NET SDK image, no other stands in for it.
/// It finds a reference with no tag too, for [`dotnet_run`] to refuse.
fn sdk(root: &Path, entries: &Entries<'_>, folder: &str) -> Result<(String, String), String> {
    let folders = Path::new(folder)
        .ancestors()
        .take_while(|folder| folder.starts_with(SUITES) && *folder != Path::new(SUITES))
        .chain([Path::new(DEFAULT_SUITE)]);
    for folder in folders {
        let folder = folder.display().to_string();
        let containerfile = format!("{folder}/Client.Containerfile");
        // A link in place of a folder can lead to a Containerfile, so it counts as one.
        let linked = entries
            .get(folder.as_str())
            .is_some_and(|(mode, _)| *mode != FOLDER);
        let entry = entries.get(containerfile.as_str());
        if entry.is_none() && !linked {
            continue;
        }
        let Some((_, blob)) = entry.filter(|(mode, _)| matches!(*mode, "100644" | "100755")) else {
            return Err(format!(
                "`{containerfile}` must be a regular file, with no link in its path"
            ));
        };
        let text = String::from_utf8(git(root, &["cat-file", "blob", blob])?)
            .map_err(|error| format!("cannot read `{containerfile}`: {error}"))?;
        let image = pinned_image(&text, DOTNET_SDK.trim_end_matches(':'))
            .filter(|image| !image.contains('$'))
            .ok_or_else(|| {
                format!("`{containerfile}` names no literal .NET SDK image in a `FROM` instruction")
            })?;
        return Ok((containerfile, image));
    }
    Err(format!(
        "no `Client.Containerfile` in its folder, a folder above it in its suite, or \
         {DEFAULT_SUITE}"
    ))
}
