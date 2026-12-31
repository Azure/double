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
/// folder that can hold several, and `command` can use it as `"$2"`. The project can use every
/// file in `tree`. The command writes to `/output`, which is `output` when it's given. `project`
/// is a path in the Linux container, so it has `/` on every host.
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
    // The paths are arguments, so the shell never reads them as script. The `bash` after the
    // script is its `$0`.
    run.arg(sdk)
        .args(["bash", "-euc"])
        .arg(dotnet_script(command))
        .args(["bash", project])
        .args(file);
    run
}

/// What the SDK's container runs for [`dotnet_run`]: `$1` is the project's folder, and `$2`,
/// when it's given, the project file.
pub(crate) fn dotnet_script(command: &str) -> String {
    format!(
        "cp -r /source /build && cd \"/build/$1\" && dotnet restore --locked-mode ${{2:+\"$2\"}} \
         && {command}"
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
