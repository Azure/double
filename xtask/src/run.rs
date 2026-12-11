//! Worktree-scoped resource lifecycle. The manifest is written before side effects.

mod manifest;
mod types;

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use manifest::{Manifest, Resource};
use types::{Kind, Runtime, State};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: cargo xtask run --runtime podman <operation>
  start                              Print a new run ID
  create ID directory ROLE           Create and print a run-owned directory name
  cleanup ID                         Remove only directories the run created";

fn arguments(args: &[String]) -> Result<(Runtime, Vec<&str>)> {
    let mut runtime = None;
    let mut operation = Vec::new();
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if arg == "--runtime" {
            if runtime.is_some() {
                return Err("specify --runtime only once".into());
            }
            runtime = Some(Runtime::parse(args.next().ok_or(USAGE)?)?);
        } else {
            operation.push(arg);
        }
    }
    Ok((runtime.ok_or(USAGE)?, operation))
}

pub(super) fn command(args: &[String]) -> Result<()> {
    let (runtime, operation) = arguments(args)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask belongs to the workspace")
        .canonicalize()?;
    let output = match operation.as_slice() {
        ["start"] => Manifest::start(&root, runtime)?.id,
        ["cleanup", id] => return cleanup(&Manifest::load(&root, id, runtime)?),
        ["create", id, "directory", role] => {
            let r = Resource::new(id, Kind::Directory, role)?;
            let run = Manifest::update(&root, id, runtime, |run| record(run, &r))?;
            fs::create_dir(run.dir.join(&r.name))
                .map_err(|e| format!("create directory {}: {e}", r.name))?;
            Manifest::update(&root, id, runtime, |run| {
                created(run, &r);
                Ok(())
            })?;
            r.name
        }
        _ => return Err(USAGE.into()),
    };
    writeln!(io::stdout(), "{output}")?;
    Ok(())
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

fn created(run: &mut Manifest, r: &Resource) {
    for e in &mut run.resources {
        if e.kind == r.kind && e.name == r.name {
            e.state = State::Created;
        }
    }
}

fn cleanup(run: &Manifest) -> Result<()> {
    // A pending directory may exist without the run having created it.
    for r in run.resources.iter().rev() {
        if r.state == State::Created {
            match fs::remove_dir_all(run.dir.join(&r.name)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                result => result?,
            }
        }
    }
    Ok(())
}
