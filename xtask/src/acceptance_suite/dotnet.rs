//! How a .NET program of an acceptance suite is compiled and run: in the SDK image that a
//! Containerfile of its suite pins, on a copy of a tree. The factory's build-the-fake check
//! includes this file too. Each crate that includes it declares the acceptance check's
//! `reference.rs`, the grammar of an image reference, as its sibling module `reference`.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use super::reference;

/// The repository of the .NET SDK image.
pub(crate) const DOTNET_SDK: &str = "/dotnet/sdk:";

/// The `engine` command that restores the .NET project in the folder `project` of `tree` in the
/// SDK image `sdk`, and runs `command` on it. `file` names the project file to restore in a
/// folder that can hold several, and `command` can use it as `"./$2"`. The project can use every
/// file in `tree`. The command writes to `/output`, which is `output` when it's given. `project`
/// is a path in the Linux container, so it has `/` on every host. A Containerfile the service
/// owns names `sdk`, so it's refused unless it's a [`pinned_reference`], and it follows `--`,
/// after which the engine reads no option.
pub(crate) fn dotnet_run(
    engine: &str,
    sdk: &str,
    tree: &Path,
    project: &str,
    file: Option<&str>,
    output: Option<&Path>,
    command: &str,
) -> Result<Command, String> {
    if !pinned_reference(sdk) {
        return Err(format!(
            "the SDK image `{sdk}` needs to be a whole reference, \
             `registry/name:tag@sha256:<64 lowercase hex digits>`, so that one commit always \
             compiles in one image and the engine never reads it as an option"
        ));
    }
    let mut run = Command::new(engine);
    run.args(["run", "--rm", "--env", "DOTNET_CLI_TELEMETRY_OPTOUT=1"])
        .arg("--volume")
        .arg(mount(tree, "/source:ro"));
    if let Some(output) = output {
        run.arg("--volume").arg(mount(output, "/output"));
    }
    // The paths are arguments, so the shell never reads them as script. The `bash` after the
    // script is its `$0`.
    run.args(["--", sdk])
        .args(["bash", "-euc"])
        .arg(dotnet_script(command))
        .args(["bash", project])
        .args(file);
    Ok(run)
}

/// Whether `image` is a whole image reference pinned to a tag and a digest:
/// `registry/name:tag@sha256:<64 lowercase hex digits>`. The acceptance check's
/// [`reference::name`] reads the name, with the distribution project's reference grammar, so a
/// reference can't start with `-` or hold whitespace; this check also needs the registry and the
/// tag that grammar leaves optional.
pub(crate) fn pinned_reference(image: &str) -> bool {
    image.split_once("@sha256:").is_some_and(|(name, hex)| {
        reference::sha256(hex) && matches!(reference::name(name), Some((Some(_), Some(_))))
    })
}

/// What the SDK's container runs for [`dotnet_run`]: `$1` is the project's folder, and `$2`,
/// when it's given, the project file. `dotnet` would read a file name that starts with `-` as an
/// option, so the script names the file as `./$2`, and `command` has to as well.
pub(crate) fn dotnet_script(command: &str) -> String {
    format!(
        "cp -r /source /build && cd \"/build/$1\" && dotnet restore --locked-mode \
         ${{2:+\"./$2\"}} && {command}"
    )
}

/// The first image of `repository`, such as [`DOTNET_SDK`], that a `FROM` instruction of a
/// Containerfile names. It reads no image that a build argument gives.
pub(crate) fn pinned_image(containerfile: &str, repository: &str) -> Option<String> {
    instructions(containerfile).iter().find_map(|instruction| {
        let mut words = instruction.split_whitespace();
        words.next()?.eq_ignore_ascii_case("FROM").then_some(())?;
        let image = words.find(|word| !word.starts_with("--"))?;
        image.contains(repository).then(|| image.to_owned())
    })
}

/// The instructions of a Containerfile, each as one line. As the Dockerfile reference describes,
/// a line that ends in the escape character continues on the next, and comment and empty lines
/// are left out, also from the middle of an instruction.
fn instructions(containerfile: &str) -> Vec<String> {
    let containerfile = containerfile.trim_start_matches('\u{feff}');
    let escape = escape_character(containerfile);
    let mut instructions = Vec::new();
    let mut instruction = String::new();
    let lines = containerfile
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'));
    for line in lines {
        if let Some(part) = line.trim_end().strip_suffix(escape) {
            instruction.push_str(part);
        } else {
            instruction.push_str(line);
            instructions.push(std::mem::take(&mut instruction));
        }
    }
    instructions.push(instruction);
    instructions
}

/// The character that continues a line: the one the `escape` parser directive names, or `\`.
/// Parser directives are the `# name=value` lines at the very top of a Containerfile, so the
/// first line that isn't one ends them.
fn escape_character(containerfile: &str) -> char {
    for line in containerfile.lines() {
        let directive = line.trim().strip_prefix('#');
        let Some((name, value)) = directive.and_then(|directive| directive.split_once('=')) else {
            break;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "escape" if value.trim() == "`" => return '`',
            "syntax" | "check" => {}
            _ => break,
        }
    }
    '\\'
}

/// The `--volume` value that mounts `source` at `target`.
pub(crate) fn mount(source: &Path, target: &str) -> OsString {
    let mut mount = source.as_os_str().to_owned();
    mount.push(":");
    mount.push(target);
    mount
}
