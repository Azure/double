//! Worktree-scoped resource lifecycle. The manifest is written before side effects.

mod engine;
mod manifest;

use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Write};

use manifest::{Manifest, Resource};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: cargo xtask run <operation> --runtime podman|docker
  start                              Print a new run ID
  create ID directory|network|volume ROLE
                                     Create and print a run-owned name
  reserve ID container|image ROLE    Record and print a name before create or build
  cleanup ID                         Remove only recorded resources";

pub(super) fn command(args: &[String]) -> Result<()> {
    let [operation @ .., flag, runtime] = args else {
        return Err(USAGE.into());
    };
    if flag != "--runtime" || !matches!(runtime.as_str(), "podman" | "docker") {
        return Err(USAGE.into());
    }
    let cwd = env::current_dir()?.canonicalize()?;
    let root = cwd
        .ancestors()
        .find(|p| p.join(".git").exists())
        .ok_or("not in a worktree")?;
    let output = match operation {
        [op] if op == "start" => Manifest::start(root, runtime)?.id,
        [op, id] if op == "cleanup" => {
            let run = Manifest::load(root, id, runtime)?;
            // Containers can hold networks, volumes, and images in use.
            for entry in run
                .resources
                .iter()
                .rev()
                .filter(|r| r.kind == "container")
                .chain(run.resources.iter().rev().filter(|r| r.kind != "container"))
            {
                if entry.kind == "directory" {
                    match fs::remove_dir_all(run.dir.join(&entry.name)) {
                        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                        result => result?,
                    }
                } else {
                    engine::remove(runtime, id, entry)?;
                }
            }
            return Ok(());
        }
        [op, id, kind, role]
            if matches!(
                (op.as_str(), kind.as_str()),
                ("create", "directory" | "network" | "volume") | ("reserve", "container" | "image")
            ) =>
        {
            let mut run = Manifest::load(root, id, runtime)?;
            let resource = Resource::new(id, kind, role)?;
            if run.resources.contains(&resource) {
                return Err("resource already recorded".into());
            }
            if kind == "directory" {
                match run.dir.join(&resource.name).symlink_metadata() {
                    Ok(_) => return Err("resource directory already exists".into()),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => return Err(e.into()),
                }
            } else if op == "create" && engine::owned(runtime, id, &resource)? {
                return Err("engine resource already exists".into());
            }
            run.resources.push(resource.clone());
            run.save()?;
            if kind == "directory" {
                fs::create_dir(run.dir.join(&resource.name))?;
            } else if op == "create" {
                engine::create(runtime, id, &resource)?;
            }
            resource.name
        }
        _ => return Err(USAGE.into()),
    };
    writeln!(io::stdout(), "{output}")?;
    Ok(())
}
