//! Finds the third-party crates that a release, or another set of programs,
//! ships.
//!
//! A release ships the executables of the packages in [`crate::release::PACKAGES`],
//! and `cargo xtask package` builds them for each target in
//! [`crate::release::BUILD_TARGETS`]. The crates linked into them
//! are the packages those packages reach through normal dependencies when
//! built for a target. Build dependencies and procedural macros run only while
//! compiling, so neither they nor the crates only they use end up in an
//! executable. Development dependencies never reach a release. Each
//! third-party crate is a package outside the workspace, whether it comes from
//! a registry or a path.
//!
//! `cargo tree` lists that set, because it resolves features and `cfg`
//! conditions the way a build does. The graph in `cargo metadata` also holds
//! crates no release build compiles, such as an optional dependency that only
//! a development dependency's feature turns on. `cargo metadata` supplies each
//! listed crate's license, repository, and source directory.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::{cargo, succeeded};

/// A third-party crate that a release ships.
#[derive(Debug)]
pub struct Crate {
    pub name: String,
    pub version: String,
    /// The SPDX license expression the crate declares.
    pub license: Option<String>,
    /// The `license-file` the crate declares, relative to `directory`.
    pub license_file: Option<String>,
    pub repository: Option<String>,
    /// The directory of the crate's source, which holds its manifest.
    pub directory: PathBuf,
}

/// The shipped crates and the workspace root of a manifest.
#[derive(Debug)]
pub struct Graph {
    pub workspace_root: PathBuf,
    /// Every shipped third-party crate, ordered by name and then version.
    pub crates: Vec<Crate>,
}

/// Reads the crates that builds of `packages` in `manifest`'s workspace link,
/// on every one of `targets`. The release passes [`crate::release::PACKAGES`]
/// and [`crate::release::BUILD_TARGETS`].
///
/// # Errors
///
/// Returns an error when `cargo metadata` or `cargo tree` fails, or when a
/// crate `cargo tree` lists can't be matched to exactly one package.
pub fn read(manifest: &Path, packages: &[&str], targets: &[&str]) -> Result<Graph, Box<dyn Error>> {
    let metadata: Value = serde_json::from_str(&succeeded(
        cargo_command("metadata", manifest)
            .args(["--format-version", "1"])
            .output()?,
        "cargo metadata",
    )?)?;
    let members: BTreeSet<&str> = array(&metadata, "workspace_members")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // Workspace members are the project's own code, not third-party crates.
    let mut own = BTreeSet::new();
    let mut third_party: BTreeMap<(&str, &str), Vec<&Value>> = BTreeMap::new();
    for package in array(&metadata, "packages")? {
        let key = (text(package, "name")?, text(package, "version")?);
        if members.contains(text(package, "id")?) {
            own.insert(key);
        } else {
            third_party.entry(key).or_default().push(package);
        }
    }

    let mut crates = BTreeMap::new();
    for target in targets {
        for (name, version) in linked(manifest, target, packages)? {
            let key = (name.as_str(), version.as_str());
            let found = third_party.get(&key).map_or(&[][..], Vec::as_slice);
            match (own.contains(&key), found) {
                (true, []) => {}
                (false, [package]) => {
                    let krate = to_crate(package)?;
                    crates.insert((krate.name.clone(), krate.version.clone()), krate);
                }
                (false, []) => {
                    return Err(format!(
                        "cargo tree lists {name} {version}, which cargo metadata doesn't"
                    )
                    .into());
                }
                _ => {
                    return Err(format!(
                        "more than one package is named {name} {version}, so the notices \
                         can't tell which one ships"
                    )
                    .into());
                }
            }
        }
    }
    Ok(Graph {
        workspace_root: PathBuf::from(text(&metadata, "workspace_root")?),
        crates: crates.into_values().collect(),
    })
}

/// Lists the name and version of every package `packages` reach through
/// normal dependencies on `target`, including `packages` themselves.
fn linked(
    manifest: &Path,
    target: &str,
    packages: &[&str],
) -> Result<BTreeSet<(String, String)>, Box<dyn Error>> {
    let mut command = cargo_command("tree", manifest);
    command
        .args(["--target", target, "--edges", "normal,no-proc-macro"])
        .args(["--prefix", "none", "--format", "{p}"]);
    for package in packages {
        command.args(["--package", package]);
    }
    let listing = succeeded(command.output()?, &format!("cargo tree for {target}"))?;
    listing
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut words = line.split_whitespace();
            match (
                words.next(),
                words.next().and_then(|word| word.strip_prefix('v')),
            ) {
                (Some(name), Some(version)) => Ok((name.to_owned(), version.to_owned())),
                _ => Err(format!("cargo tree printed a line that isn't a package: {line}").into()),
            }
        })
        .collect()
}

/// A Cargo `subcommand` that reads `manifest` offline and from its lock file.
fn cargo_command(subcommand: &str, manifest: &Path) -> Command {
    let mut command = Command::new(cargo());
    command
        .args([subcommand, "--locked", "--offline", "--manifest-path"])
        .arg(manifest);
    command
}

fn to_crate(package: &Value) -> Result<Crate, Box<dyn Error>> {
    let manifest = Path::new(text(package, "manifest_path")?);
    let optional = |key: &str| package[key].as_str().map(str::to_owned);
    Ok(Crate {
        name: text(package, "name")?.to_owned(),
        version: text(package, "version")?.to_owned(),
        license: optional("license"),
        license_file: optional("license_file"),
        repository: optional("repository"),
        directory: manifest
            .parent()
            .ok_or_else(|| format!("{} has no parent directory", manifest.display()))?
            .to_owned(),
    })
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, Box<dyn Error>> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("cargo metadata has no text {key}").into())
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>, Box<dyn Error>> {
    value[key]
        .as_array()
        .ok_or_else(|| format!("cargo metadata has no list {key}").into())
}
