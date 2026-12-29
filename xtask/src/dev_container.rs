//! Compares the rustup and cargo-deny pins in the dev container's, the acceptance
//! tools image's, and the sample's Containerfiles with `xtask/ci/prepare.sh`, which CI and
//! releases install them from, and checks that the release workflow names one
//! rust-crate-release revision.
//!
//! The Containerfiles repeat `RUSTUP_VERSION`, `RUSTUP_SHA256`, and, for Arm
//! machines, `RUSTUP_AARCH64_SHA256`, and the dev container's also
//! `CARGO_DENY_VERSION`. These are variables of `xtask/ci/prepare.sh`, and each
//! copy must match. Their base image and Rust toolchain are build arguments
//! with no default, which `xtask/ci/build-args.sh` reads from
//! `xtask/ci/azure-linux-image` and `rust-toolchain.toml`, so they hold no copy.
//!
//! The release workflow names the rust-crate-release revision three times, in the
//! release job's `uses:` line and `tool-ref` input and in the source job's
//! `RCR_REF`, and they must match.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use yaml_rust2::YamlLoader;

use crate::workspace_root;

/// Each Containerfile, relative to the workspace root, with the build arguments
/// that the prepare script sets as variables of the same name. The first is the
/// dev container's; the others don't install cargo-deny.
const CONTAINERFILES: [(&str, &[&str]); 3] = [
    (
        ".devcontainer/Containerfile",
        &[
            "RUSTUP_VERSION",
            "RUSTUP_SHA256",
            "RUSTUP_AARCH64_SHA256",
            "CARGO_DENY_VERSION",
        ],
    ),
    (
        "factory/checks/acceptance/Containerfile",
        &["RUSTUP_VERSION", "RUSTUP_SHA256", "RUSTUP_AARCH64_SHA256"],
    ),
    (
        "samples/contoso-dotnet/.devcontainer/Containerfile",
        &["RUSTUP_VERSION", "RUSTUP_SHA256", "RUSTUP_AARCH64_SHA256"],
    ),
];
const SCRIPT: &str = "xtask/ci/prepare.sh";
const RELEASE: &str = ".github/workflows/release.yml";

/// The contents of the files that the pins come from.
struct Sources {
    script: String,
}

/// Checks the pins in each workspace Containerfile, or only in `containerfile`,
/// and the release workflow's rust-crate-release revisions, and prints a
/// summary. `containerfile` has the pins of the workspace Containerfile whose
/// path it ends with, or else of the dev container's.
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
    let mut expected = Vec::new();
    for &name in script_pins {
        expected.push((name, SCRIPT, script_variable(&sources.script, name)?));
    }

    let mut findings = Vec::new();
    for (name, source, value) in &expected {
        let Some(value) = value else {
            findings.push(format!("{name}: {source} doesn't set this pin"));
            continue;
        };
        let prefix = format!("ARG {name}=");
        let actual = single(
            containerfile
                .lines()
                .filter_map(|line| line.strip_prefix(prefix.as_str())),
        );
        match actual {
            Ok(None) => findings.push(format!(
                "{name}: {file} doesn't set this pin; {source} sets {value}"
            )),
            Ok(Some(actual)) if actual.trim() != value => findings.push(format!(
                "{name}: {file} sets {}, but {source} sets {value}",
                actual.trim()
            )),
            Ok(Some(_)) => {}
            Err(count) => findings.push(format!("{name}: {file} sets this pin {count} times")),
        }
    }
    Ok((expected.len(), findings))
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

/// Returns the value of the script line `NAME=value`, which sets a variable at the
/// top level of the script.
pub(crate) fn script_variable(script: &str, name: &str) -> Result<Option<String>, Box<dyn Error>> {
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
    use super::release_tool;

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
