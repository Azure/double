//! `cargo xtask coverage`, which checks a pinned service's routes, covering tests, and the
//! operations table on its page against its pinned REST specification, and writes the table and
//! the specification snapshot.
//!
//! The task builds product crates, which never build on the host, so from contract
//! [`BUILD_IMAGE`] the check runs it in the pinned build image, as the acceptance check runs its
//! own cargo commands, unless `DOUBLE_PROMPTS_HOST_CARGO=1` opts out and keeps the host's cargo.
//! `DOUBLE_PROMPTS_BUILD_IMAGE=1` opts a run on an earlier contract in, so a run whose workflow
//! froze its commands before the build image also keeps product crates off the host. Either
//! variable changes only where the task runs, not what the check checks.
//! `prompts --xtask-coverage` runs the task the same way for a build that has to write the table
//! or refresh the snapshot.

use crate::{Defect, defect};
use factory_build_image::{Access, Cargo};
use std::{
    io::{self, Write},
    path::Path,
    process::{Command, ExitCode, Stdio},
};

/// The comment that starts the operations table.
const START: &str = "<!-- operations:start -->";

/// The contract from which the check runs `cargo xtask coverage` in the pinned build image.
pub(crate) const BUILD_IMAGE: u8 = 13;

/// The variable that, set to `1`, keeps `cargo xtask coverage` on the host's cargo.
const HOST_CARGO: &str = "DOUBLE_PROMPTS_HOST_CARGO";

/// The variable that, set to `1`, runs `cargo xtask coverage` in the build image under any
/// contract.
const IMAGE_CARGO: &str = "DOUBLE_PROMPTS_BUILD_IMAGE";

/// The folder, relative to the repository root, that the task's write modes change.
const WRITES: &str = "docs/services";

/// Where `cargo xtask coverage` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// The host's cargo, which a run on a contract before [`BUILD_IMAGE`] keeps.
    Host,
    /// A container of the pinned build image.
    Image,
}

/// Where a check under `contract` runs the task: in the build image from [`BUILD_IMAGE`], or
/// under any contract when `DOUBLE_PROMPTS_BUILD_IMAGE=1` opts in, unless
/// `DOUBLE_PROMPTS_HOST_CARGO=1` opts out. Setting both is an error.
pub(crate) fn place(contract: u8) -> Result<Place, String> {
    match (opted(HOST_CARGO), opted(IMAGE_CARGO)) {
        (true, true) => Err(format!(
            "{HOST_CARGO}=1 and {IMAGE_CARGO}=1 are both set; set at most one: the first keeps \
             `cargo xtask coverage` on the host's cargo, the second runs it in the build image"
        )),
        (false, true) => Ok(Place::Image),
        (false, false) if contract >= BUILD_IMAGE => Ok(Place::Image),
        (true | false, false) => Ok(Place::Host),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn opted(variable: &str) -> bool {
    std::env::var_os(variable).is_some_and(|value| value == "1")
}

/// A defect for each finding of the check when the build-the-fake step builds a service with a
/// `spec` pin: a route whose method or path differs from its operation, an operation without a
/// covering test, a stale table, and the rest. The build fixes them before the docs step runs.
pub(crate) fn build(root: &Path, place: Place) -> Vec<Defect> {
    match findings(root, place) {
        Ok(found) => found
            .into_iter()
            .map(|line| defect("operations-check", line))
            .collect(),
        Err(error) => vec![defect("operations-check", error)],
    }
}

/// A defect for each finding about a service page when `page` holds an operations table: a stale
/// table, a missing page or markers, or a table without a pin. The build-the-fake check already
/// reports the findings about routes and tests. When the task fails and no line names a file, such
/// as when it can't read the registry or doesn't build, its output is the defect, since the task
/// stopped before it checked any page.
pub(crate) fn page(root: &Path, page: &str, place: Place) -> Vec<Defect> {
    if !page.contains(START) {
        return Vec::new();
    }
    match findings(root, place) {
        Ok(found) if !found.is_empty() && !found.iter().any(|line| names_a_file(line)) => {
            vec![defect("operations-check", found.join("\n"))]
        }
        Ok(found) => found
            .into_iter()
            .filter(|line| about_a_page(line))
            .map(|line| defect("operations-check", line))
            .collect(),
        Err(error) => vec![defect("operations-check", error)],
    }
}

/// Whether an output line is a finding about a file, which it names first as a repository path.
fn names_a_file(line: &str) -> bool {
    line.split_whitespace()
        .next()
        .is_some_and(|file| file.contains('/'))
}

/// Whether a finding is about a service page, which it names first.
fn about_a_page(finding: &str) -> bool {
    finding
        .split_whitespace()
        .next()
        .is_some_and(|file| file.starts_with("docs/services/") && file.ends_with("/README.md"))
}

/// A `cargo` command with `args` for the task in the repository at `root`, and the build image it
/// runs in, which is removed when dropped. The command has `access` in the image, and the
/// image's provisioning log records it.
fn cargo(
    root: &Path,
    place: Place,
    access: &Access,
    args: &[&str],
) -> Result<(Command, Option<factory_build_image::Build>), String> {
    let (mut command, build) = match place {
        Place::Host => {
            let mut command = Cargo::Host.command();
            // Cargo's own log would otherwise come before the task's findings.
            command.env_remove("CARGO_LOG");
            // The task builds in the repository's own target folder, not in one the caller set.
            command.env_remove("CARGO_TARGET_DIR");
            (command, None)
        }
        Place::Image => {
            let (cargo, build) = factory_build_image::build_image(root, None)
                .map_err(|error| format!("cannot provision the build image: {error}"))?;
            (cargo.with(access), Some(build))
        }
    };
    command.current_dir(root).args(args);
    if let Some(build) = &build {
        // Built from the program and arguments, because a command's debug form on Unix starts
        // with its working folder.
        let words: Vec<String> = std::iter::once(command.get_program())
            .chain(command.get_args())
            .map(|word| format!("{:?}", word.to_string_lossy()))
            .collect();
        let line = format!("The coverage task runs: {}", words.join(" "));
        let _ = writeln!(io::stderr(), "{line}");
        build.note(&line);
    }
    Ok((command, build))
}

/// The findings that `cargo xtask coverage --check` prints in the repository at `root`, one per
/// line, or why it couldn't run. A finding run in the build image names the command that
/// carries out its remedy there.
fn findings(root: &Path, place: Place) -> Result<Vec<String>, String> {
    let args = ["--quiet", "--locked", "xtask", "coverage", "--check"];
    let (mut command, build) = cargo(root, place, &Access::default(), &args)?;
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run `cargo xtask coverage --check`: {error}"))?;
    drop(build);
    if output.status.success() {
        return Ok(Vec::new());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let text = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    if text.is_empty() {
        return Err(format!(
            "`cargo xtask coverage --check` failed with {} and printed nothing",
            output.status
        ));
    }
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| match place {
            Place::Host => line.to_owned(),
            Place::Image => remedy(line),
        })
        .collect())
}

/// `finding` with each remedy that names the host's `cargo xtask coverage` naming
/// `prompts --xtask-coverage`, which runs the same task in the build image.
fn remedy(finding: &str) -> String {
    finding
        .replace(
            "`cargo xtask coverage --refresh`",
            "`prompts --xtask-coverage --refresh`",
        )
        .replace("`cargo xtask coverage`", "`prompts --xtask-coverage`")
}

/// Runs `cargo xtask coverage` with `flag`, `--check`, `--refresh`, or none to write the tables,
/// in the repository that holds the working directory, in the build image unless
/// `DOUBLE_PROMPTS_HOST_CARGO=1` opts out, which is an error alongside
/// `DOUBLE_PROMPTS_BUILD_IMAGE=1`. The write modes may change only `docs/services`, and
/// only `--refresh`, which reads the pinned specifications, reaches the network. Returns the
/// task's exit status.
pub(crate) fn coverage(flag: Option<&str>) -> Result<ExitCode, String> {
    let access = match flag {
        Some("--check") => Access::default(),
        Some("--refresh") => Access {
            writes: vec![WRITES.to_owned()],
            network: true,
        },
        _ => Access {
            writes: vec![WRITES.to_owned()],
            network: false,
        },
    };
    let place = place(BUILD_IMAGE)?;
    let mut args = vec!["--locked", "xtask", "coverage"];
    args.extend(flag);
    let (mut command, build) = cargo(Path::new("."), place, &access, &args)?;
    let status = command
        .stdin(Stdio::null())
        .status()
        .map_err(|error| format!("cannot run `cargo xtask coverage`: {error}"))?;
    drop(build);
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::from(2),
    })
}
