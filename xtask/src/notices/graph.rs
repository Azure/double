//! Finds the crates that Azure Double ships, from `cargo metadata`.
//!
//! The shipped crates are the workspace members other than `xtask`, and every
//! crate they reach through normal and build dependencies on any release
//! target. Development dependencies never reach a release. Each third-party
//! crate is a package outside the workspace, whether it comes from a registry
//! or a path.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::Value;

use crate::cargo;

/// The targets a release builds for. The notices cover the crates each of them
/// links, so a crate used on only one target still gets its notice.
pub const RELEASE_TARGETS: [&str; 1] = ["x86_64-unknown-linux-gnu"];

/// Workspace members that never ship.
const UNSHIPPED_MEMBERS: [&str; 1] = ["xtask"];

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

/// Reads the dependency graph of `manifest` for every release target.
///
/// # Errors
///
/// Returns an error when `cargo metadata` fails or reports a graph this
/// function can't read.
pub fn read(manifest: &Path) -> Result<Graph, Box<dyn Error>> {
    let mut workspace_root = None;
    let mut crates = BTreeMap::new();
    for target in RELEASE_TARGETS {
        let metadata = metadata(manifest, target)?;
        workspace_root = Some(PathBuf::from(text(&metadata, "workspace_root")?));
        for package in shipped(&metadata)? {
            let found = to_crate(package)?;
            crates.insert((found.name.clone(), found.version.clone()), found);
        }
    }
    Ok(Graph {
        workspace_root: workspace_root.ok_or("no release target is listed")?,
        crates: crates.into_values().collect(),
    })
}

fn metadata(manifest: &Path, target: &str) -> Result<Value, Box<dyn Error>> {
    let mut command = std::process::Command::new(cargo());
    let output = command
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .args(["--filter-platform", target, "--manifest-path"])
        .arg(manifest)
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("could not start cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata for {target} failed with {}:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

/// Returns the packages outside the workspace that the shipped members reach
/// through normal and build dependencies.
fn shipped(metadata: &Value) -> Result<Vec<&Value>, Box<dyn Error>> {
    let packages: BTreeMap<&str, &Value> = array(metadata, "packages")?
        .iter()
        .map(|package| Ok((text(package, "id")?, package)))
        .collect::<Result<_, Box<dyn Error>>>()?;
    let resolve = metadata
        .get("resolve")
        .ok_or("cargo metadata reports no dependency graph")?;
    let nodes: BTreeMap<&str, &Value> = array(resolve, "nodes")?
        .iter()
        .map(|node| Ok((text(node, "id")?, node)))
        .collect::<Result<_, Box<dyn Error>>>()?;
    let members: BTreeSet<&str> = array(metadata, "workspace_members")?
        .iter()
        .filter_map(Value::as_str)
        .collect();

    let mut pending: Vec<&str> = members
        .iter()
        .copied()
        .filter(|id| {
            packages
                .get(id)
                .and_then(|package| package["name"].as_str())
                .is_some_and(|name| !UNSHIPPED_MEMBERS.contains(&name))
        })
        .collect();
    let mut reached = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !reached.insert(id) {
            continue;
        }
        let node = nodes
            .get(id)
            .ok_or_else(|| format!("cargo metadata has no graph node for {id}"))?;
        for dependency in array(node, "deps")? {
            if ships(dependency)? {
                pending.push(text(dependency, "pkg")?);
            }
        }
    }
    reached
        .into_iter()
        .filter(|id| !members.contains(id))
        .map(|id| {
            packages
                .get(id)
                .copied()
                .ok_or_else(|| format!("cargo metadata has no package {id}").into())
        })
        .collect()
}

/// Whether a dependency edge is a normal or build dependency. An edge with
/// only development kinds never reaches a release.
fn ships(dependency: &Value) -> Result<bool, Box<dyn Error>> {
    Ok(array(dependency, "dep_kinds")?
        .iter()
        .any(|kind| kind["kind"].is_null() || kind["kind"] == "build"))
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
