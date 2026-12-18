//! Compares the version pins in the dev container's Containerfile, and the release
//! workflow's container image, with the files CI and releases read them from.
//!
//! A Containerfile can't read another file for its `FROM` image or its build
//! arguments, so it repeats these values. Each copy must match its source:
//!
//! | Containerfile pin | Source |
//! |---|---|
//! | `FROM` | `xtask/ci/azure-linux-image` |
//! | `RUST_TOOLCHAIN` | `channel` in `rust-toolchain.toml` |
//! | `RUSTUP_VERSION`, `RUSTUP_SHA256`, `CARGO_DENY_VERSION` | The variables of `xtask/ci/prepare.sh` |
//!
//! The release workflow's `container` input can't read a file either, so it
//! repeats `xtask/ci/azure-linux-image` too.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use toml::Table;
use yaml_rust2::YamlLoader;

use crate::workspace_root;

/// The Containerfile, relative to the workspace root.
const CONTAINERFILE: &str = ".devcontainer/Containerfile";
const IMAGE: &str = "xtask/ci/azure-linux-image";
const TOOLCHAIN: &str = "rust-toolchain.toml";
const SCRIPT: &str = "xtask/ci/prepare.sh";
const RELEASE: &str = ".github/workflows/release.yml";

/// Build arguments that the prepare script sets as variables of the same name.
const SCRIPT_PINS: [&str; 3] = ["RUSTUP_VERSION", "RUSTUP_SHA256", "CARGO_DENY_VERSION"];

/// Checks the pins in `containerfile`, or in the workspace's Containerfile when
/// `None`, and prints a summary.
///
/// # Errors
///
/// Returns an error that lists every pin that is missing or differs from its
/// source, or an error when a file can't be read.
pub fn run(containerfile: Option<&Path>) -> Result<(), Box<dyn Error>> {
    let root = workspace_root();
    let path = containerfile.map_or_else(|| root.join(CONTAINERFILE), Path::to_path_buf);
    let (pins, findings) = check(
        &read(&path)?,
        &read(&root.join(IMAGE))?,
        &read(&root.join(TOOLCHAIN))?,
        &read(&root.join(SCRIPT))?,
        &read(&root.join(RELEASE))?,
    )?;

    if findings.is_empty() {
        writeln!(
            io::stdout(),
            "ok: the {} pins in {} and the container in {RELEASE} match their sources",
            pins,
            path.display()
        )?;
        Ok(())
    } else {
        Err(format!(
            "{}\n{} dev container pin findings",
            findings.join("\n"),
            findings.len()
        )
        .into())
    }
}

/// Compares the Containerfile's pins and the release workflow's container image
/// with their sources, given as file contents. Returns the number of Containerfile
/// pins and one finding for each copy that is missing or differs.
fn check(
    containerfile: &str,
    image: &str,
    toolchain: &str,
    script: &str,
    workflow: &str,
) -> Result<(usize, Vec<String>), Box<dyn Error>> {
    let mut expected = vec![
        ("FROM", IMAGE, Some(image.trim().to_owned())),
        ("RUST_TOOLCHAIN", TOOLCHAIN, channel(toolchain)?),
    ];
    for name in SCRIPT_PINS {
        expected.push((name, SCRIPT, script_variable(script, name)?));
    }

    let mut findings = Vec::new();
    for (name, source, value) in &expected {
        let Some(value) = value else {
            findings.push(format!("{name}: {source} doesn't set this pin"));
            continue;
        };
        let actual = if *name == "FROM" {
            single(
                containerfile
                    .lines()
                    .filter_map(|line| line.strip_prefix("FROM ")),
            )
        } else {
            let prefix = format!("ARG {name}=");
            single(
                containerfile
                    .lines()
                    .filter_map(|line| line.strip_prefix(prefix.as_str())),
            )
        };
        match actual {
            Ok(Some(actual)) if actual.trim() == value => {}
            Ok(Some(actual)) => findings.push(format!(
                "{name}: the Containerfile sets {}, but {source} sets {value}",
                actual.trim()
            )),
            Ok(None) => findings.push(format!(
                "{name}: the Containerfile doesn't set this pin; {source} sets {value}"
            )),
            Err(count) => findings.push(format!(
                "{name}: the Containerfile sets this pin {count} times"
            )),
        }
    }

    findings.extend(release_container(workflow, image.trim()));
    Ok((expected.len(), findings))
}

/// Returns a finding unless the release workflow's `jobs.release.with.container`
/// input is `image`.
fn release_container(workflow: &str, image: &str) -> Option<String> {
    let docs = match YamlLoader::load_from_str(workflow) {
        Ok(docs) => docs,
        Err(error) => return Some(format!("container: can't parse {RELEASE}: {error}")),
    };
    match docs
        .first()
        .and_then(|doc| doc["jobs"]["release"]["with"]["container"].as_str())
    {
        Some(actual) if actual == image => None,
        Some(actual) => Some(format!(
            "container: {RELEASE} sets {actual}, but {IMAGE} sets {image}"
        )),
        None => Some(format!(
            "container: {RELEASE} doesn't set jobs.release.with.container; {IMAGE} sets {image}"
        )),
    }
}

fn read(path: &Path) -> Result<String, Box<dyn Error>> {
    fs::read_to_string(path)
        .map_err(|error| format!("can't read {}: {error}", path.display()).into())
}

/// Returns the only item, `None` when there is none, or the count when there are several.
fn single<'a>(mut items: impl Iterator<Item = &'a str>) -> Result<Option<&'a str>, usize> {
    match (items.next(), items.next()) {
        (None, _) => Ok(None),
        (Some(item), None) => Ok(Some(item)),
        (Some(_), Some(_)) => Err(2 + items.count()),
    }
}

/// Returns `toolchain.channel` from a `rust-toolchain.toml` file.
fn channel(toolchain: &str) -> Result<Option<String>, Box<dyn Error>> {
    let table: Table = toolchain.parse()?;
    Ok(table
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("channel"))
        .and_then(|channel| channel.as_str())
        .map(str::to_owned))
}

/// Returns the value of the script line `NAME=value`, which sets a variable at the
/// top level of the script.
fn script_variable(script: &str, name: &str) -> Result<Option<String>, Box<dyn Error>> {
    let key = format!("{name}=");
    single(
        script
            .lines()
            .filter_map(|line| line.strip_prefix(key.as_str())),
    )
    .map(|value| value.map(|value| value.trim().to_owned()))
    .map_err(|count| format!("{SCRIPT} sets {name} {count} times").into())
}

#[cfg(test)]
mod tests {
    use super::{check, release_container};

    const IMAGE: &str = "mcr.microsoft.com/azurelinux/core:4@sha256:1111";
    const OTHER: &str = "mcr.microsoft.com/azurelinux/core:4@sha256:2222";

    fn workflow(other_job: &str, release_with: &str) -> String {
        format!(
            "name: Release\njobs:\n  other:\n    runs-on: ubuntu-24.04\n{other_job}  release:\n    uses: owner/repo/.github/workflows/release.yml@0000\n    with:\n      tool-ref: '0000'\n{release_with}"
        )
    }

    /// The workspace's own files, with the release workflow's image changed.
    #[test]
    fn check_reports_a_release_image_mismatch() {
        let root = crate::workspace_root();
        let read = |path: &str| std::fs::read_to_string(root.join(path)).expect("readable");
        let image = read(super::IMAGE);
        let workflow = read(super::RELEASE).replace(image.trim(), OTHER);
        let (_, matching) = check(
            &read(super::CONTAINERFILE),
            &image,
            &read(super::TOOLCHAIN),
            &read(super::SCRIPT),
            &read(super::RELEASE),
        )
        .expect("the workspace's files parse");
        assert_eq!(matching, Vec::<String>::new());
        let (_, findings) = check(
            &read(super::CONTAINERFILE),
            &image,
            &read(super::TOOLCHAIN),
            &read(super::SCRIPT),
            &workflow,
        )
        .expect("the workspace's files parse");
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(findings[0].starts_with("container: ") && findings[0].contains(OTHER));
    }

    #[test]
    fn release_container_matches_image() {
        let workflow = workflow("", &format!("      container: {IMAGE}\n"));
        assert_eq!(release_container(&workflow, IMAGE), None);
    }

    #[test]
    fn release_container_accepts_quotes_and_inline_comment() {
        let workflow = workflow("", &format!("      container: '{IMAGE}' # the CI image\n"));
        assert_eq!(release_container(&workflow, IMAGE), None);
    }

    #[test]
    fn release_container_rejects_other_image() {
        let workflow = workflow("", &format!("      container: {OTHER}\n"));
        let finding = release_container(&workflow, IMAGE).expect("a finding");
        assert!(
            finding.contains(OTHER) && finding.contains(IMAGE),
            "{finding}"
        );
    }

    #[test]
    fn release_container_ignores_other_jobs() {
        let elsewhere = format!("    container: {IMAGE}\n");
        let missing = workflow(&elsewhere, "      toolchain: '1.100.1'\n");
        assert!(
            release_container(&missing, IMAGE)
                .expect("a finding")
                .contains("doesn't set jobs.release.with.container")
        );
        let wrong = workflow(&elsewhere, &format!("      container: {OTHER}\n"));
        assert!(
            release_container(&wrong, IMAGE)
                .expect("a finding")
                .contains(OTHER)
        );
    }

    #[test]
    fn release_container_ignores_examples_in_multiline_values() {
        let example = format!(
            "    steps:\n      - run: |\n          release:\n            with:\n              container: {IMAGE}\n"
        );
        let workflow = workflow(&example, &format!("      container: {OTHER}\n"));
        assert!(
            release_container(&workflow, IMAGE)
                .expect("a finding")
                .contains(OTHER)
        );
    }

    #[test]
    fn release_container_reports_invalid_yaml() {
        assert!(
            release_container("jobs: [\n", IMAGE)
                .expect("a finding")
                .contains("can't parse")
        );
    }

    #[test]
    fn release_container_ignores_keys_outside_with() {
        let workflow = format!(
            "jobs:\n  release:\n    container: {IMAGE}\n    with:\n      toolchain: '1.100.1'\n"
        );
        assert!(release_container(&workflow, IMAGE).is_some());
    }
}
