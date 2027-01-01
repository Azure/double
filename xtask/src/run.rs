//! Worktree-scoped resource lifecycle. The manifest is written before side effects.

mod engine;
mod isolated;
mod manifest;
pub(crate) mod ownership;
mod types;

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

pub(crate) use engine::LABEL;
use manifest::{Manifest, Resource};
use types::{Kind, Port, Runtime, State};

pub(super) use isolated::acceptance;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: cargo xtask run --runtime podman <operation>
  start                              Print a new run ID
  create ID directory|network|volume ROLE
                                     Create and print a run-created name
  reserve ID container|image ROLE    Record and print a name before create or build
  publish ID ROLE PORT IMAGE [-- COMMAND ...]
                                     Start a container on its own internal network
                                     and print its loopback TCP port
  cleanup ID                         Remove only resources the run created";

struct Arguments<'a> {
    runtime: Runtime,
    operation: Vec<&'a str>,
    /// Everything after the first `--`, passed on unchanged.
    child: Option<&'a [String]>,
}

fn arguments(args: &[String]) -> Result<Arguments<'_>> {
    let (own, child) = match args.iter().position(|arg| arg == "--") {
        Some(at) => (&args[..at], Some(&args[at + 1..])),
        None => (args, None),
    };
    let mut runtime = None;
    let mut operation = Vec::new();
    let mut own = own.iter().map(String::as_str);
    while let Some(arg) = own.next() {
        if arg == "--runtime" {
            if runtime.is_some() {
                return Err("specify --runtime only once".into());
            }
            runtime = Some(Runtime::parse(own.next().ok_or(USAGE)?)?);
        } else {
            operation.push(arg);
        }
    }
    Ok(Arguments {
        runtime: runtime.ok_or(USAGE)?,
        operation,
        child,
    })
}

pub(super) fn command(args: &[String]) -> Result<()> {
    let Arguments {
        runtime,
        operation,
        child,
    } = arguments(args)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask belongs to the workspace")
        .canonicalize()?;
    let output = match (operation.as_slice(), child) {
        (["start"], None) => Manifest::start(&root, runtime)?.id,
        (["cleanup", id], None) => return cleanup(&Manifest::load(&root, id, runtime)?),
        (
            [
                "create",
                id,
                kind @ ("directory" | "network" | "volume"),
                role,
            ],
            None,
        ) => create(&root, runtime, id, Kind::parse(kind)?, role)?.name,
        (["reserve", id, kind @ ("container" | "image"), role], None) => {
            let r = Resource::new(id, Kind::parse(kind)?, role)?;
            Manifest::update(&root, id, runtime, |run| record(run, &r))?;
            r.name
        }
        (["publish", id, role, port, image], child) => {
            let container: NonZeroU16 = port.parse()?;
            let network = create(&root, runtime, id, Kind::Network, role)?;
            let (r, _) = begin(&root, runtime, id, Kind::Container, role)?;
            let host = engine::publish(
                runtime,
                id,
                &r,
                &network.name,
                container,
                image,
                child.unwrap_or_default(),
            )?;
            Manifest::update(&root, id, runtime, |run| {
                created(run, &r, Some(Port { container, host }));
                Ok(())
            })?;
            host.to_string()
        }
        _ => return Err(USAGE.into()),
    };
    writeln!(io::stdout(), "{output}")?;
    Ok(())
}

/// Records a resource the run is about to create as pending.
fn begin(
    root: &Path,
    runtime: Runtime,
    id: &str,
    kind: Kind,
    role: &str,
) -> Result<(Resource, Manifest)> {
    let r = Resource::new(id, kind, role)?;
    if kind != Kind::Directory {
        // Check the run before asking the engine about the name.
        Manifest::load(root, id, runtime)?;
        if engine::owned(runtime, id, &r)? {
            return Err("engine resource already exists".into());
        }
    }
    let run = Manifest::update(root, id, runtime, |run| record(run, &r))?;
    Ok((r, run))
}

fn create(root: &Path, runtime: Runtime, id: &str, kind: Kind, role: &str) -> Result<Resource> {
    let (r, run) = begin(root, runtime, id, kind, role)?;
    if kind == Kind::Directory {
        fs::create_dir(run.dir.join(&r.name))
            .map_err(|e| format!("create directory {}: {e}", r.name))?;
    } else {
        engine::create(runtime, id, &r)?;
    }
    Manifest::update(root, id, runtime, |run| {
        created(run, &r, None);
        Ok(())
    })?;
    Ok(r)
}

fn record(run: &mut Manifest, r: &Resource) -> Result<()> {
    if run
        .resources
        .iter()
        .any(|e| e.kind == r.kind && e.name == r.name)
    {
        return Err("resource already recorded".into());
    }
    run.resources.push(r.clone());
    Ok(())
}

fn created(run: &mut Manifest, r: &Resource, port: Option<Port>) {
    for e in &mut run.resources {
        if e.kind == r.kind && e.name == r.name {
            e.state = State::Created;
            e.port = port;
        }
    }
}

fn cleanup(run: &Manifest) -> Result<()> {
    // Containers can hold networks, volumes, and images in use.
    let entries = run.resources.iter().rev();
    for r in entries
        .clone()
        .filter(|r| r.kind == Kind::Container)
        .chain(entries.filter(|r| r.kind != Kind::Container))
    {
        match r.kind {
            // A pending directory may exist without the run having created it.
            Kind::Directory if r.state == State::Created => {
                match fs::remove_dir_all(run.dir.join(&r.name)) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    result => result?,
                }
            }
            Kind::Directory => (),
            // The ownership label shows whether the run made an engine resource.
            _ => engine::remove(run.runtime, &run.id, r)?,
        }
    }
    Ok(())
}

/// A run that isolates a task's directories and containers.
pub(crate) struct Run {
    root: PathBuf,
    /// The run's ID, which each recorded container carries in its `LABEL`.
    pub id: String,
}

impl Run {
    /// Starts a run for this worktree.
    pub(crate) fn start() -> Result<Self> {
        Self::at(crate::workspace_root())
    }

    pub(crate) fn at(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let id = Manifest::start(&root, Runtime::Podman)?.id;
        Ok(Self { root, id })
    }

    /// Creates a fresh directory without starting the container engine.
    pub(crate) fn directory(&self, role: &str) -> Result<PathBuf> {
        let r = create(&self.root, Runtime::Podman, &self.id, Kind::Directory, role)?;
        let run = Manifest::load(&self.root, &self.id, Runtime::Podman)?;
        Ok(run.dir.join(r.name))
    }

    /// Records a container for `role` and returns its name. Create the container with that name
    /// and with `LABEL` set to the run's ID.
    pub(crate) fn reserve_container(&self, role: &str) -> Result<String> {
        let r = Resource::new(&self.id, Kind::Container, role)?;
        Manifest::update(&self.root, &self.id, Runtime::Podman, |run| record(run, &r))?;
        Ok(r.name)
    }

    /// Records an image for `role` and returns its name. Build the image with that tag and with
    /// `LABEL` set to the run's ID.
    pub(crate) fn reserve_image(&self, role: &str) -> Result<String> {
        let r = Resource::new(&self.id, Kind::Image, role)?;
        Manifest::update(&self.root, &self.id, Runtime::Podman, |run| record(run, &r))?;
        Ok(r.name)
    }

    /// Removes the resources the run recorded and created.
    pub(crate) fn cleanup(&self) -> Result<()> {
        cleanup(&Manifest::load(&self.root, &self.id, Runtime::Podman)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_records_each_container_before_the_task_creates_it() {
        let run = Run::start().unwrap();
        let name = run.reserve_container("machine").unwrap();
        assert_eq!(name, format!("double-{}-machine", run.id));
        run.reserve_container("machine").unwrap_err();
        let manifest = Manifest::load(&run.root, &run.id, Runtime::Podman).unwrap();
        let [container] = manifest.resources.as_slice() else {
            panic!("expected one recorded resource");
        };
        assert!(container.kind == Kind::Container);
        assert_eq!(container.name, name);
        assert!(container.state == State::Pending);
        fs::remove_dir_all(&manifest.dir).unwrap();
    }
}
