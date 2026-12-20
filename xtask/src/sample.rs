//! Builds and tests a sample as `cargo xtask sample <name> build|test`. `build` builds the sample's
//! dev container image from its Containerfile. `test` builds it, then runs the sample's tests in
//! that image with no network, as a developer's offline dev container does. The Samples workflow
//! runs `test` for each sample in its matrix. To add a sample, add an entry to [`SAMPLES`] and to
//! that matrix.

use std::error::Error;
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::artifact_check::ENGINE;
use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask sample <name> build|test";

/// A sample that the task checks.
struct Sample {
    /// The name of the sample's folder under `samples/`, and of its entry in the workflow's matrix.
    name: &'static str,
    /// The sample's folder, relative to the workspace root.
    directory: &'static str,
    /// The sample's dev container Containerfile, relative to the workspace root. Its build context
    /// is the workspace root.
    containerfile: &'static str,
    /// The script that runs the sample's tests as the image's `dev` account, with the sample
    /// mounted read-only at `/src`. It copies the sample, because a build writes next to the
    /// projects, and restores the packages only from the image's prepared folder, as the sample's
    /// launcher does.
    tests: &'static str,
}

/// Copies the sample from its read-only mount at `/src` into `$HOME/sample` and enters it. The
/// copy leaves out `bin` and `obj` folders: a build's output from another machine, or an earlier
/// build, would break this one's build, and `tar` and `rsync` aren't in the image.
macro_rules! copy_sample {
    () => {
        r#"mkdir "$HOME/sample"
cd /src
find . -type d \( -name bin -o -name obj \) -prune -o -type f -print0 | xargs -0 cp --parents -t "$HOME/sample"
cd "$HOME/sample"
"#
    };
}

const SAMPLES: &[Sample] = &[Sample {
    name: "contoso-dotnet",
    directory: "samples/contoso-dotnet",
    containerfile: "samples/contoso-dotnet/.devcontainer/Containerfile",
    tests: concat!(
        copy_sample!(),
        r#"dotnet restore tests/ContosoExpenses.Tests --locked-mode --source "$HOME/.nuget/packages" -p:NuGetAudit=false --verbosity quiet
dotnet test tests/ContosoExpenses.Tests --no-restore --nologo"#
    ),
}];

/// What the task does with a sample.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Action {
    /// Builds the sample's dev container image.
    Build,
    /// Builds the image, then runs the sample's tests in it.
    Test,
}

/// Builds the image of the sample that the arguments name, and with `test` runs its tests in it.
/// The image keeps its tag, `localhost/<name>-sample:ci`, so a later run reuses its layers.
///
/// # Errors
///
/// Returns an error when the arguments don't name one sample and one action, or when Podman can't
/// pull the base image, build the sample's image, or run its tests, or when the tests fail.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let (sample, action) = parse(args)?;
    let root = workspace_root();
    let tag = format!("localhost/{}-sample:ci", sample.name);
    engine(&words(["pull", crate::azure_linux_image()]))?;
    engine(&build(sample, root, &tag, &build_arguments(root)?))?;
    if action == Action::Test {
        engine(&test(sample, root, &tag))?;
    }
    Ok(())
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<(&'static Sample, Action), String> {
    let mut args = args.into_iter();
    let (Some(name), Some(action), None) = (args.next(), args.next(), args.next()) else {
        return Err(USAGE.into());
    };
    let action = match action.to_str() {
        Some("build") => Action::Build,
        Some("test") => Action::Test,
        _ => return Err(USAGE.into()),
    };
    let name = name.to_string_lossy();
    let sample = SAMPLES
        .iter()
        .find(|sample| sample.name == name)
        .ok_or_else(|| {
            let known: Vec<_> = SAMPLES.iter().map(|sample| sample.name).collect();
            format!(
                "{name} isn't a sample that the task checks. The samples are: {}.",
                known.join(", ")
            )
        })?;
    Ok((sample, action))
}

/// The `--build-arg NAME=value` flags that the Containerfile build takes, from the `NAME=value`
/// lines that `xtask/ci/build-args.sh` prints for the base image and the Rust toolchain.
fn build_arguments(root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let output = Command::new("sh")
        .arg(root.join("xtask/ci/build-args.sh"))
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "xtask/ci/build-args.sh failed: {}{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(build_flags(&String::from_utf8_lossy(&output.stdout)))
}

fn build_flags(lines: &str) -> Vec<String> {
    lines
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .flat_map(|line| ["--build-arg".to_owned(), line.to_owned()])
        .collect()
}

fn build(sample: &Sample, root: &Path, tag: &str, arguments: &[String]) -> Vec<String> {
    let mut command = words(["build", "--pull=never"]);
    command.extend_from_slice(arguments);
    command.extend(words([
        "--file",
        &root.join(sample.containerfile).display().to_string(),
        "--tag",
        tag,
        &root.display().to_string(),
    ]));
    command
}

fn words<const N: usize>(args: [&str; N]) -> Vec<String> {
    args.map(str::to_owned).to_vec()
}

fn test(sample: &Sample, root: &Path, tag: &str) -> Vec<String> {
    words([
        "run",
        "--rm",
        "--pull=never",
        "--network",
        "none",
        "--user",
        "dev",
        "--volume",
        &format!("{}:/src:ro", root.join(sample.directory).display()),
        tag,
        "bash",
        "-euo",
        "pipefail",
        "-c",
        sample.tests,
    ])
}

/// Runs the engine with `args`, showing its output.
fn engine(args: &[String]) -> Result<(), Box<dyn Error>> {
    let status = Command::new(ENGINE)
        .args(args)
        .stdin(Stdio::null())
        .status()
        .map_err(|error| format!("could not start {ENGINE}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "{ENGINE} {} failed: {status}",
            args.first().map_or("", String::as_str)
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yaml_rust2::YamlLoader;

    const WORKFLOW: &str = include_str!("../../.github/workflows/samples.yml");

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_sample_and_an_action_are_the_two_arguments() {
        let (sample, action) = parse(args(&["contoso-dotnet", "test"])).unwrap();
        assert_eq!((sample.name, action), ("contoso-dotnet", Action::Test));
        let (_, action) = parse(args(&["contoso-dotnet", "build"])).unwrap();
        assert_eq!(action, Action::Build);
    }

    #[test]
    fn a_missing_extra_or_unknown_argument_shows_the_usage() {
        for bad in [
            &[][..],
            &["contoso-dotnet"],
            &["contoso-dotnet", "start"],
            &["contoso-dotnet", "test", "more"],
        ] {
            assert_eq!(parse(args(bad)).err().as_deref(), Some(USAGE), "{bad:?}");
        }
    }

    #[test]
    fn an_unknown_name_lists_the_samples() {
        let error = parse(args(&["nothing", "test"])).err().unwrap();
        assert_eq!(
            error,
            "nothing isn't a sample that the task checks. The samples are: contoso-dotnet."
        );
    }

    #[test]
    fn the_build_passes_each_pinned_value_as_a_build_argument_and_uses_the_workspace_as_context() {
        let sample = &SAMPLES[0];
        let flags =
            build_flags("AZURE_LINUX_IMAGE=mcr.example/linux@sha256:1\n\nRUST_TOOLCHAIN=1.99.0\n");
        let command = build(sample, Path::new("/work"), "localhost/x:ci", &flags);

        assert_eq!(
            command,
            [
                "build",
                "--pull=never",
                "--build-arg",
                "AZURE_LINUX_IMAGE=mcr.example/linux@sha256:1",
                "--build-arg",
                "RUST_TOOLCHAIN=1.99.0",
                "--file",
                "/work/samples/contoso-dotnet/.devcontainer/Containerfile",
                "--tag",
                "localhost/x:ci",
                "/work",
            ]
        );
    }

    #[test]
    fn the_pinned_values_come_from_the_script_that_the_dev_containers_use() {
        let flags = build_arguments(workspace_root()).unwrap();

        let names: Vec<_> = flags
            .chunks(2)
            .map(|pair| (pair[0].as_str(), pair[1].split('=').next().unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                ("--build-arg", "AZURE_LINUX_IMAGE"),
                ("--build-arg", "RUST_TOOLCHAIN")
            ]
        );
        assert!(flags[1].ends_with(crate::azure_linux_image()), "{flags:?}");
    }

    #[test]
    fn the_tests_run_offline_as_dev_on_a_read_only_copy_of_the_sample() {
        let sample = &SAMPLES[0];
        let command = test(sample, Path::new("/work"), "localhost/x:ci");

        let joined = command.join(" ");
        assert!(joined.contains("--network none --user dev"), "{joined}");
        assert!(
            joined.contains("--volume /work/samples/contoso-dotnet:/src:ro localhost/x:ci"),
            "{joined}"
        );
        assert!(command.last().unwrap().contains("dotnet test"));
    }

    #[test]
    fn the_script_copies_the_sample_without_its_build_output() {
        for sample in SAMPLES {
            assert!(
                sample
                    .tests
                    .contains(r"find . -type d \( -name bin -o -name obj \) -prune"),
                "{}",
                sample.tests
            );
            assert!(!sample.tests.contains("cp -r"), "{}", sample.tests);
        }
    }

    #[test]
    fn each_sample_has_its_folder_and_containerfile() {
        let root = workspace_root();
        for sample in SAMPLES {
            assert!(
                root.join(sample.directory).is_dir(),
                "{} has no folder",
                sample.name
            );
            assert!(
                root.join(sample.containerfile).is_file(),
                "{} has no Containerfile",
                sample.name
            );
            assert_eq!(sample.directory, format!("samples/{}", sample.name));
        }
    }

    #[test]
    fn the_workflow_matrix_lists_exactly_the_samples_the_task_knows() {
        let docs = YamlLoader::load_from_str(WORKFLOW).unwrap();
        let entries = docs[0]["jobs"]["sample"]["strategy"]["matrix"]["entry"]
            .as_vec()
            .unwrap();
        let mut listed: Vec<_> = entries
            .iter()
            .map(|entry| entry["name"].as_str().unwrap())
            .collect();
        let mut known: Vec<_> = SAMPLES.iter().map(|sample| sample.name).collect();
        listed.sort_unstable();
        known.sort_unstable();
        assert_eq!(listed, known);
    }
}
