//! Compares the version pins in the dev container's Containerfile with the files
//! CI reads them from.
//!
//! A Containerfile can't read another file for its `FROM` image or its build
//! arguments, so it repeats these values. Each copy must match its source:
//!
//! | Containerfile pin | Source |
//! |---|---|
//! | `FROM` | `xtask/ci/azure-linux-image` |
//! | `RUST_TOOLCHAIN` | `channel` in `rust-toolchain.toml` |
//! | `RUSTUP_VERSION`, `RUSTUP_SHA256`, `CARGO_DENY_VERSION` | The environment of `.github/workflows/ci.yml` |

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use toml::Table;

use crate::workspace_root;

/// The Containerfile, relative to the workspace root.
const CONTAINERFILE: &str = ".devcontainer/Containerfile";
const IMAGE: &str = "xtask/ci/azure-linux-image";
const TOOLCHAIN: &str = "rust-toolchain.toml";
const WORKFLOW: &str = ".github/workflows/ci.yml";

/// Build arguments that the CI workflow sets under the same name in its environment.
const WORKFLOW_PINS: [&str; 3] = ["RUSTUP_VERSION", "RUSTUP_SHA256", "CARGO_DENY_VERSION"];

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
    let containerfile = read(&path)?;
    let workflow = read(&root.join(WORKFLOW))?;

    let mut expected = vec![
        (
            "FROM",
            IMAGE,
            Some(read(&root.join(IMAGE))?.trim().to_owned()),
        ),
        (
            "RUST_TOOLCHAIN",
            TOOLCHAIN,
            channel(&read(&root.join(TOOLCHAIN))?)?,
        ),
    ];
    for name in WORKFLOW_PINS {
        expected.push((name, WORKFLOW, workflow_env(&workflow, name)?));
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

    if findings.is_empty() {
        writeln!(
            io::stdout(),
            "ok: the {} pins in {} match their sources",
            expected.len(),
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

/// Returns the value of the workflow line `NAME: value`, as the CI job's
/// environment sets it.
fn workflow_env(workflow: &str, name: &str) -> Result<Option<String>, Box<dyn Error>> {
    let key = format!("{name}:");
    single(
        workflow
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix(key.as_str())),
    )
    .map(|value| value.map(|value| value.trim().to_owned()))
    .map_err(|count| format!("{WORKFLOW} sets {name} {count} times").into())
}
