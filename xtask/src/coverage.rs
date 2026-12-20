//! Checks the operations snapshot against each pinned REST specification, as
//! `cargo xtask coverage`.
//!
//! The service registry pins each service's specification: a commit of Azure/azure-rest-api-specs,
//! the API version Azure Double emulates, and the specification files. The operations snapshot
//! holds each pinned file's operations, so the check runs offline; `--refresh` reads the snapshot
//! again from the specs repository. `--check` fails when the snapshot doesn't hold exactly one
//! entry for each pin, read at the pin's commit, version, and files.

mod check;
mod pins;
mod snapshot;

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use self::check::{REGISTRY, SNAPSHOT};
use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask coverage (--check | --refresh) [<root>]";

/// What the task does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Checks the snapshot.
    Check,
    /// Reads the snapshot again from the specs repository, then checks it.
    Refresh,
}

/// Runs the task with its command-line arguments.
///
/// # Errors
///
/// Returns an error that lists every finding, or says what the task couldn't read or write.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut mode = None;
    let mut root = None;
    for arg in args {
        match arg.to_str() {
            Some("--check") if mode.is_none() => mode = Some(Mode::Check),
            Some("--refresh") if mode.is_none() => mode = Some(Mode::Refresh),
            Some(other) if !other.starts_with('-') && root.is_none() => {
                root = Some(PathBuf::from(other));
            }
            _ => return Err(USAGE.into()),
        }
    }
    let mode = mode.ok_or(USAGE)?;
    let root = root.as_deref().unwrap_or_else(|| workspace_root());
    let pins = pins::read(&read(root, REGISTRY)?)?;
    let specs = if mode == Mode::Refresh {
        let specs = snapshot::refresh(&pins, &snapshot::curl)?;
        write(root, SNAPSHOT, &snapshot::to_text(&specs))?;
        specs
    } else {
        snapshot::from_text(&read(root, SNAPSHOT)?)?
    };
    let findings = check::findings(&pins, &specs);
    if !findings.is_empty() {
        return Err(findings.join("\n").into());
    }
    writeln!(
        io::stdout(),
        "The operations snapshot matches the spec pins."
    )?;
    Ok(())
}

fn read(root: &Path, file: &str) -> Result<String, String> {
    fs::read_to_string(root.join(file)).map_err(|error| format!("Couldn't read {file}: {error}."))
}

fn write(root: &Path, file: &str, text: &str) -> Result<(), String> {
    fs::write(root.join(file), text).map_err(|error| format!("Couldn't write {file}: {error}."))
}
