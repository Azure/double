//! How a .NET program of an acceptance suite is compiled and run: in the SDK image that a
//! Containerfile of its suite pins, on a copy of a tree. The factory's build-the-fake check
//! includes this file too.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// The repository of the .NET SDK image.
pub(crate) const DOTNET_SDK: &str = "/dotnet/sdk:";

/// The `engine` command that restores the .NET project in the folder `project` of `tree` in the
/// SDK image `sdk`, and runs `command` on it. `file` names the project file to restore in a
/// folder that can hold several. The project can use every file in `tree`. The command writes to
/// `/output`, which is `output` when it's given. `project` is a path in the Linux container, so
/// it has `/` on every host.
pub(crate) fn dotnet_run(
    engine: &str,
    sdk: &str,
    tree: &Path,
    project: &str,
    file: Option<&str>,
    output: Option<&Path>,
    command: &str,
) -> Command {
    let mut run = Command::new(engine);
    run.args(["run", "--rm", "--env", "DOTNET_CLI_TELEMETRY_OPTOUT=1"])
        .arg("--volume")
        .arg(mount(tree, "/source:ro"));
    if let Some(output) = output {
        run.arg("--volume").arg(mount(output, "/output"));
    }
    run.arg(sdk)
        .args(["bash", "-euc"])
        .arg(dotnet_script(project, file, command));
    run
}

/// What the SDK's container runs for [`dotnet_run`].
pub(crate) fn dotnet_script(project: &str, file: Option<&str>, command: &str) -> String {
    let file = file.map_or_else(String::new, |file| format!(" '{file}'"));
    format!(
        "cp -r /source /build && cd /build/{project} && dotnet restore --locked-mode{file} && {command}"
    )
}

/// The first image of `repository`, such as [`DOTNET_SDK`], that a Containerfile builds from.
pub(crate) fn pinned_image<'a>(containerfile: &'a str, repository: &str) -> Option<&'a str> {
    containerfile
        .lines()
        .filter_map(|line| line.strip_prefix("FROM "))
        .filter_map(|rest| rest.split_whitespace().next())
        .find(|image| image.contains(repository))
}

/// The `--volume` value that mounts `source` at `target`.
pub(crate) fn mount(source: &Path, target: &str) -> OsString {
    let mut mount = source.as_os_str().to_owned();
    mount.push(":");
    mount.push(target);
    mount
}
