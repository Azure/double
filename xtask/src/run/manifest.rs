//! The recovery ledger contains names, not arbitrary paths or engine arguments.
//!
//! Each change writes the next numbered version of the manifest. A writer that
//! finds its version number already taken reloads the manifest and tries again,
//! so concurrent changes to one run are all kept.

use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Kind, Port, Result, Runtime, State};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Resource {
    pub kind: Kind,
    role: String,
    pub name: String,
    pub state: State,
    pub port: Option<Port>,
}

impl Resource {
    pub fn new(id: &str, kind: Kind, role: &str) -> Result<Self> {
        if role.is_empty()
            || role.len() > 32
            || role.starts_with('-')
            || role.ends_with('-')
            || !role
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Err(
                "use 1 to 32 lowercase letters or digits, with optional interior hyphens".into(),
            );
        }
        let name = match kind {
            Kind::Image => format!("localhost/double-{role}:{id}"),
            _ => format!("double-{id}-{role}"),
        };
        Ok(Self {
            kind,
            role: role.into(),
            name,
            state: State::Pending,
            port: None,
        })
    }
}

pub(super) struct Manifest {
    pub id: String,
    pub dir: PathBuf,
    pub runtime: Runtime,
    pub resources: Vec<Resource>,
    version: u64,
}

fn tree_hash(root: &Path) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in root.as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn check_dir(dir: &Path) -> Result<()> {
    if !dir.symlink_metadata()?.file_type().is_dir() || dir.canonicalize()? != dir {
        return Err("run storage must be a worktree-local directory".into());
    }
    Ok(())
}

fn storage(root: &Path, create: bool) -> Result<PathBuf> {
    let mut dir = root.to_owned();
    for component in ["target", "hermetic"] {
        dir.push(component);
        if create {
            match fs::create_dir(&dir) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                result => result?,
            }
        }
        check_dir(&dir)?;
    }
    Ok(dir)
}

fn parse_version(name: &str) -> Option<u64> {
    name.strip_suffix(".json")?.parse().ok()
}

impl Manifest {
    #[expect(
        clippy::disallowed_methods,
        reason = "tooling draws a unique name, not a reproducible value"
    )]
    pub fn start(root: &Path, runtime: Runtime) -> Result<Self> {
        let base = storage(root, true)?;
        let id = format!(
            "{}-{:016x}",
            tree_hash(root),
            RandomState::new().hash_one(root)
        );
        let dir = base.join(&id);
        fs::create_dir(&dir)?;
        fs::create_dir(dir.join("manifest"))?;
        let run = Self {
            dir,
            id,
            runtime,
            resources: Vec::new(),
            version: 0,
        };
        run.write(0)?;
        Ok(run)
    }

    pub fn load(root: &Path, id: &str, runtime: Runtime) -> Result<Self> {
        let (tree, nonce) = id.split_once('-').ok_or("invalid run ID")?;
        if tree != tree_hash(root)
            || nonce.len() != 16
            || !nonce.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid run ID for this worktree".into());
        }
        let dir = storage(root, false)?.join(id);
        check_dir(&dir)?;
        let versions = dir.join("manifest");
        check_dir(&versions)?;
        let mut latest = None;
        for entry in fs::read_dir(&versions)? {
            latest = latest.max(entry?.file_name().to_str().and_then(parse_version));
        }
        let version = latest.ok_or("missing manifest")?;
        let file = versions.join(format!("{version}.json"));
        if !file.symlink_metadata()?.is_file() {
            return Err("expected a regular manifest file".into());
        }
        let doc: Value = serde_json::from_reader(File::open(file)?)?;
        if doc["run"] != id || doc["runtime"] != runtime.name() {
            return Err("manifest run or runtime mismatch".into());
        }
        let mut resources = Vec::new();
        for r in doc["resources"].as_array().ok_or("invalid resource list")? {
            let mut resource = Resource::new(
                id,
                Kind::parse(r["kind"].as_str().ok_or("missing kind")?)?,
                r["role"].as_str().ok_or("missing role")?,
            )?;
            resource.state = State::parse(r["state"].as_str().ok_or("missing state")?)?;
            if r["name"] != resource.name
                || resources
                    .iter()
                    .any(|e: &Resource| e.kind == resource.kind && e.name == resource.name)
            {
                return Err("invalid manifest resource".into());
            }
            if let Some(binding) = r.get("port") {
                if resource.kind != Kind::Container || binding["address"] != "127.0.0.1" {
                    return Err("invalid published port".into());
                }
                let number = |key: &str| {
                    binding[key]
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .and_then(NonZeroU16::new)
                        .ok_or("invalid port number")
                };
                resource.port = Some(Port {
                    host: number("host")?,
                    container: number("container")?,
                });
            }
            resources.push(resource);
        }
        Ok(Self {
            dir,
            id: id.into(),
            runtime,
            resources,
            version,
        })
    }

    /// Applies `change` to the current manifest and saves the result as the
    /// next version. If another process saved that version first, the change
    /// is applied again to the newer manifest.
    pub fn update(
        root: &Path,
        id: &str,
        runtime: Runtime,
        change: impl Fn(&mut Self) -> Result<()>,
    ) -> Result<Self> {
        loop {
            let mut run = Self::load(root, id, runtime)?;
            change(&mut run)?;
            if run.write(run.version + 1)? {
                return Ok(run);
            }
        }
    }

    /// Saves the manifest as `version` unless that version already exists.
    #[expect(
        clippy::disallowed_methods,
        reason = "tooling draws a unique name, not a reproducible value"
    )]
    fn write(&self, version: u64) -> Result<bool> {
        let entries: Vec<_> = self
            .resources
            .iter()
            .map(|r| {
                let mut entry = json!({"kind": r.kind.name(), "name": r.name, "role": r.role, "state": r.state.name()});
                if let Some(p) = &r.port {
                    entry["port"] =
                        json!({"address": "127.0.0.1", "container": p.container, "host": p.host});
                }
                entry
            })
            .collect();
        let doc = json!({"run": self.id, "runtime": self.runtime.name(), "resources": entries});
        let dir = self.dir.join("manifest");
        let next = dir.join(format!(
            ".next-{:016x}",
            RandomState::new().hash_one(&self.id)
        ));
        let mut file = File::create_new(&next)?;
        serde_json::to_writer_pretty(&mut file, &doc)?;
        writeln!(file)?;
        file.sync_all()?;
        drop(file);
        // Linking fails if the name exists, so only one writer gets each version.
        let linked = fs::hard_link(&next, dir.join(format!("{version}.json")));
        fs::remove_file(next)?;
        match linked {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_cannot_form_invalid_image_repositories_or_paths() {
        for role in ["", "client-", "../peer", "-option", "two/parts", "UPPER"] {
            assert!(Resource::new("run", Kind::Image, role).is_err(), "{role}");
        }
        Resource::new("run", Kind::Image, "client-2").expect("a hyphen between words is valid");
    }
}
