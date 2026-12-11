//! The recovery ledger contains names, not arbitrary paths or engine arguments.

use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{BuildHasher, Hash, Hasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::Result;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Resource {
    pub kind: String,
    role: String,
    pub name: String,
}

impl Resource {
    pub fn new(id: &str, kind: &str, role: &str) -> Result<Self> {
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
            "image" => format!("localhost/double-{role}:{id}"),
            "directory" | "container" | "network" | "volume" => format!("double-{id}-{role}"),
            _ => return Err("unknown resource kind".into()),
        };
        Ok(Self {
            kind: kind.into(),
            role: role.into(),
            name,
        })
    }
}

pub(super) struct Manifest {
    pub id: String,
    pub dir: PathBuf,
    runtime: String,
    pub resources: Vec<Resource>,
}

fn tree_hash(root: &Path) -> String {
    let mut hash = DefaultHasher::new();
    root.hash(&mut hash);
    format!("{:016x}", hash.finish())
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

impl Manifest {
    pub fn start(root: &Path, runtime: &str) -> Result<Self> {
        let base = storage(root, true)?;
        let id = format!(
            "{}-{:016x}",
            tree_hash(root),
            RandomState::new().hash_one(root)
        );
        let dir = base.join(&id);
        fs::create_dir(&dir)?;
        let run = Self {
            dir,
            id,
            runtime: runtime.into(),
            resources: Vec::new(),
        };
        run.save()?;
        Ok(run)
    }

    pub fn load(root: &Path, id: &str, runtime: &str) -> Result<Self> {
        let (tree, nonce) = id.split_once('-').ok_or("invalid run ID")?;
        if tree != tree_hash(root)
            || nonce.len() != 16
            || !nonce.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid run ID for this worktree".into());
        }
        let dir = storage(root, false)?.join(id);
        check_dir(&dir)?;
        let file = dir.join("manifest.json");
        if !file.symlink_metadata()?.is_file() {
            return Err("expected a regular manifest file".into());
        }
        let doc: Value = serde_json::from_reader(File::open(file)?)?;
        if doc["run"] != id || doc["runtime"] != runtime {
            return Err("manifest run or runtime mismatch".into());
        }
        let mut resources = Vec::new();
        for r in doc["resources"].as_array().ok_or("invalid resource list")? {
            let resource = Resource::new(
                id,
                r["kind"].as_str().ok_or("missing kind")?,
                r["role"].as_str().ok_or("missing role")?,
            )?;
            if r["name"] != resource.name || resources.contains(&resource) {
                return Err("invalid manifest resource".into());
            }
            resources.push(resource);
        }
        Ok(Self {
            dir,
            id: id.into(),
            runtime: runtime.into(),
            resources,
        })
    }

    pub fn save(&self) -> Result<()> {
        let entries: Vec<_> = self
            .resources
            .iter()
            .map(|r| {
                json!({
                    "kind": r.kind, "name": r.name, "role": r.role
                })
            })
            .collect();
        let doc = json!({"run": self.id, "runtime": self.runtime, "resources": entries});
        let next = self.dir.join(format!(
            ".manifest-{:016x}",
            RandomState::new().hash_one(&self.id)
        ));
        let mut file = File::create_new(&next)?;
        serde_json::to_writer_pretty(&mut file, &doc)?;
        writeln!(file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(next, self.dir.join("manifest.json"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_cannot_form_invalid_image_repositories_or_paths() {
        for role in ["", "client-", "../peer", "-option", "two/parts", "UPPER"] {
            assert!(Resource::new("run", "image", role).is_err(), "{role}");
        }
        Resource::new("run", "image", "client-2").expect("a hyphen between words is valid");
    }
}
