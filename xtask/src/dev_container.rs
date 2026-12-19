//! Compares the version pins in the dev container's Containerfile and in the
//! sample's Containerfile, and the release workflow's container image, with the
//! files CI and releases read them from.
//!
//! A Containerfile can't read another file for its `FROM` image or its build
//! arguments, so it repeats these values. Each copy must match its source:
//!
//! | Containerfile pin | Source |
//! |---|---|
//! | `FROM`, on every `FROM` line | `xtask/ci/azure-linux-image` |
//! | `RUST_TOOLCHAIN` | `channel` in `rust-toolchain.toml` |
//! | `RUSTUP_VERSION`, `RUSTUP_SHA256`, and in the dev container `CARGO_DENY_VERSION` | The variables of `xtask/ci/prepare.sh` |
//!
//! The release workflow's `container` input can't read a file either, so it
//! repeats `xtask/ci/azure-linux-image` too. The workflow also names the
//! rust-crate-release revision three times, in the release job's `uses:` line and
//! `tool-ref` input and in the source job's `RCR_REF`, and they must match.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use toml::Table;
use yaml_rust2::YamlLoader;

use crate::workspace_root;

/// Each Containerfile, relative to the workspace root, with the build arguments
/// that the prepare script sets as variables of the same name. The first is the
/// dev container's; the sample doesn't install cargo-deny.
const CONTAINERFILES: [(&str, &[&str]); 2] = [
    (
        ".devcontainer/Containerfile",
        &["RUSTUP_VERSION", "RUSTUP_SHA256", "CARGO_DENY_VERSION"],
    ),
    (
        "samples/contoso-dotnet/.devcontainer/Containerfile",
        &["RUSTUP_VERSION", "RUSTUP_SHA256"],
    ),
];
const IMAGE: &str = "xtask/ci/azure-linux-image";
const TOOLCHAIN: &str = "rust-toolchain.toml";
const SCRIPT: &str = "xtask/ci/prepare.sh";
const RELEASE: &str = ".github/workflows/release.yml";

/// The contents of the files that the pins come from.
struct Sources {
    image: String,
    toolchain: String,
    script: String,
}

/// Checks the pins in each workspace Containerfile, or only in `containerfile`,
/// and the release workflow's container, and prints a summary. `containerfile`
/// has the pins of the workspace Containerfile whose path it ends with, or else
/// of the dev container's.
///
/// # Errors
///
/// Returns an error that lists every pin that is missing or differs from its
/// source, or an error when a file can't be read.
pub fn run(containerfile: Option<&Path>) -> Result<(), Box<dyn Error>> {
    let root = workspace_root();
    let checks: Vec<(PathBuf, &[&str])> = match containerfile {
        None => CONTAINERFILES
            .iter()
            .map(|(relative, pins)| (root.join(relative), *pins))
            .collect(),
        Some(path) => {
            let pins = CONTAINERFILES
                .iter()
                .filter(|(relative, _)| path.ends_with(relative))
                .max_by_key(|(relative, _)| relative.len())
                .map_or(CONTAINERFILES[0].1, |(_, pins)| *pins);
            vec![(path.to_path_buf(), pins)]
        }
    };
    let sources = Sources {
        image: read(&root.join(IMAGE))?,
        toolchain: read(&root.join(TOOLCHAIN))?,
        script: read(&root.join(SCRIPT))?,
    };

    let mut findings = Vec::new();
    let mut summaries = Vec::new();
    for (path, script_pins) in checks {
        let file = path.display().to_string();
        let (count, found) = check(&file, &read(&path)?, script_pins, &sources)?;
        findings.extend(found);
        summaries.push(format!(
            "ok: the {count} pins in {file} match their sources"
        ));
    }
    let release = read(&root.join(RELEASE))?;
    findings.extend(release_container(&release, sources.image.trim()));
    summaries.push(format!("ok: the container in {RELEASE} matches {IMAGE}"));
    findings.extend(release_tool(&release));
    summaries.push(format!("ok: the release tool revisions in {RELEASE} match"));

    if findings.is_empty() {
        writeln!(io::stdout(), "{}", summaries.join("\n"))?;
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

/// Compares the pins in `containerfile`, the contents of the Containerfile at
/// `file`, with their sources. Returns the number of pins and one finding for
/// each copy that is missing or differs.
fn check(
    file: &str,
    containerfile: &str,
    script_pins: &[&str],
    sources: &Sources,
) -> Result<(usize, Vec<String>), Box<dyn Error>> {
    let mut expected = vec![
        ("FROM", IMAGE, Some(sources.image.trim().to_owned())),
        ("RUST_TOOLCHAIN", TOOLCHAIN, channel(&sources.toolchain)?),
    ];
    for &name in script_pins {
        expected.push((name, SCRIPT, script_variable(&sources.script, name)?));
    }

    let mut findings = Vec::new();
    for (name, source, value) in &expected {
        let Some(value) = value else {
            findings.push(format!("{name}: {source} doesn't set this pin"));
            continue;
        };
        let actual: Result<Vec<&str>, usize> = if *name == "FROM" {
            let mut images = Vec::new();
            for (index, line) in containerfile
                .trim_start_matches('\u{feff}')
                .lines()
                .enumerate()
            {
                match from_image(line) {
                    Ok(Some(image)) => images.push(image),
                    Ok(None) => {}
                    Err(()) => findings.push(format!(
                        "FROM: {file}:{}: expected FROM [--platform=<platform>] <image> [AS <stage>] on one line",
                        index + 1
                    )),
                }
            }
            Ok(images)
        } else {
            let prefix = format!("ARG {name}=");
            single(
                containerfile
                    .lines()
                    .filter_map(|line| line.strip_prefix(prefix.as_str())),
            )
            .map(|actual| actual.into_iter().collect())
        };
        match actual {
            Ok(actual) if actual.is_empty() => findings.push(format!(
                "{name}: {file} doesn't set this pin; {source} sets {value}"
            )),
            Ok(actual) => findings.extend(
                actual
                    .into_iter()
                    .filter(|actual| actual.trim() != value)
                    .map(|actual| {
                        format!(
                            "{name}: {file} sets {}, but {source} sets {value}",
                            actual.trim()
                        )
                    }),
            ),
            Err(count) => findings.push(format!("{name}: {file} sets this pin {count} times")),
        }
    }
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

/// Compares the rust-crate-release revisions in `workflow`, the release workflow: the ref
/// after `@` in `jobs.release.uses`, `jobs.release.with.tool-ref`, and
/// `jobs.source.env.RCR_REF`, which installs the tool that selects a channel build's version.
/// Returns one finding when one is missing or they differ.
fn release_tool(workflow: &str) -> Option<String> {
    let docs = match YamlLoader::load_from_str(workflow) {
        Ok(docs) => docs,
        Err(error) => return Some(format!("release tool: can't parse {RELEASE}: {error}")),
    };
    let doc = docs.first()?;
    let revisions = [
        (
            "jobs.release.uses",
            doc["jobs"]["release"]["uses"]
                .as_str()
                .and_then(|uses| uses.rsplit_once('@'))
                .map(|(_, revision)| revision),
        ),
        (
            "jobs.release.with.tool-ref",
            doc["jobs"]["release"]["with"]["tool-ref"].as_str(),
        ),
        (
            "jobs.source.env.RCR_REF",
            doc["jobs"]["source"]["env"]["RCR_REF"].as_str(),
        ),
    ];
    if revisions
        .iter()
        .all(|(_, revision)| revision.is_some() && *revision == revisions[0].1)
    {
        return None;
    }
    let listed: Vec<String> = revisions
        .iter()
        .map(|(key, revision)| format!("{key} = {}", revision.unwrap_or("(missing)")))
        .collect();
    Some(format!(
        "release tool: {RELEASE} must name one rust-crate-release revision, but has {}",
        listed.join(", ")
    ))
}

/// Reads a single-line FROM instruction, independent of instruction and AS casing.
fn from_image(line: &str) -> Result<Option<&str>, ()> {
    let mut fields = line.split_ascii_whitespace();
    let Some(instruction) = fields.next() else {
        return Ok(None);
    };
    if let Some(prefix) = instruction.strip_suffix(['\\', '`'])
        && !prefix.is_empty()
        && "FROM"
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    {
        return Err(());
    }
    if !instruction.eq_ignore_ascii_case("FROM") {
        return Ok(None);
    }
    if line.trim_end().ends_with(['\\', '`']) {
        return Err(());
    }
    let mut image = fields.next().ok_or(())?;
    if image
        .strip_prefix("--platform=")
        .is_some_and(|platform| !platform.is_empty())
    {
        image = fields.next().ok_or(())?;
    }
    if image.starts_with("--") {
        return Err(());
    }
    match (fields.next(), fields.next(), fields.next()) {
        (None, None, None) => Ok(Some(image)),
        (Some(alias), Some(_), None) if alias.eq_ignore_ascii_case("AS") => Ok(Some(image)),
        _ => Err(()),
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
    use super::{Sources, check, release_container, release_tool};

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
        let sources = Sources {
            image: read(super::IMAGE),
            toolchain: read(super::TOOLCHAIN),
            script: read(super::SCRIPT),
        };
        let image = sources.image.trim();
        let (file, pins) = super::CONTAINERFILES[0];
        let (_, matching) =
            check(file, &read(file), pins, &sources).expect("the workspace's files parse");
        assert_eq!(matching, Vec::<String>::new());
        assert_eq!(release_container(&read(super::RELEASE), image), None);
        assert_eq!(release_tool(&read(super::RELEASE)), None);
        let workflow = read(super::RELEASE).replace(image, OTHER);
        let finding = release_container(&workflow, image).expect("a finding");
        assert!(finding.starts_with("container: ") && finding.contains(OTHER));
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

    fn tool_workflow(uses: &str, tool_ref: &str, rcr_ref: &str) -> String {
        format!(
            "jobs:\n  source:\n    env:\n      RCR_REF: {rcr_ref}\n  release:\n    uses: owner/repo/.github/workflows/release.yml@{uses} # a comment\n    with:\n      tool-ref: {tool_ref}\n"
        )
    }

    #[test]
    fn release_tool_revisions_match() {
        assert_eq!(release_tool(&tool_workflow("aaaa", "aaaa", "aaaa")), None);
        assert_eq!(
            release_tool(&tool_workflow("aaaa", "'aaaa'", "\"aaaa\"")),
            None
        );
    }

    #[test]
    fn release_tool_reports_a_revision_that_differs_or_is_missing() {
        for (uses, tool_ref, rcr_ref) in [
            ("bbbb", "aaaa", "aaaa"),
            ("aaaa", "bbbb", "aaaa"),
            ("aaaa", "aaaa", "bbbb"),
        ] {
            let finding = release_tool(&tool_workflow(uses, tool_ref, rcr_ref)).expect("a finding");
            assert_eq!(
                finding,
                format!(
                    "release tool: .github/workflows/release.yml must name one rust-crate-release \
                     revision, but has jobs.release.uses = {uses}, jobs.release.with.tool-ref = \
                     {tool_ref}, jobs.source.env.RCR_REF = {rcr_ref}"
                )
            );
        }
        let missing =
            "jobs:\n  release:\n    uses: owner/repo/w.yml@aaaa\n    with:\n      tool-ref: aaaa\n";
        assert!(
            release_tool(missing)
                .expect("a finding")
                .ends_with("jobs.source.env.RCR_REF = (missing)")
        );
        assert!(
            release_tool("jobs: [\n")
                .expect("a finding")
                .contains("can't parse")
        );
    }
}
