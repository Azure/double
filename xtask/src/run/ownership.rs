//! Run IDs, resource names, ownership checks, and run storage that every tool sharing the
//! engine uses the same way: the run harness, and the factory's build image crate, which
//! includes this file because it can't depend on `xtask`.
//!
//! A run's ID joins a hash of its worktree's path with a random nonce, so runs from different
//! worktrees, or from different clients of one remote engine, never share a name. Every engine
//! resource a run creates carries a label with the run's ID, and the run removes a resource only
//! after the engine reports that label, so no run removes another run's resource.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// The 64-bit FNV-1a hash of `bytes`, as 16 hexadecimal digits.
pub fn hash(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The hash of the worktree path at `root` that starts each of its runs' IDs.
pub fn tree_hash(root: &Path) -> String {
    hash(root.as_os_str().as_encoded_bytes())
}

/// A new run ID for the worktree at `root`: its tree hash and a random nonce.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling draws a unique name, not a reproducible value"
)]
pub fn run_id(root: &Path) -> String {
    format!(
        "{}-{:016x}",
        tree_hash(root),
        RandomState::new().hash_one(root)
    )
}

/// The name of the run `id`'s resource of engine `kind` with `role`.
pub fn resource_name(id: &str, kind: &str, role: &str) -> Result<String, String> {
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
    Ok(match kind {
        "image" => format!("localhost/double-{role}:{id}"),
        _ => format!("double-{id}-{role}"),
    })
}

fn engine(program: &str, args: &[&str]) -> Result<Output, String> {
    Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("start {program}: {e}"))
}

/// Whether the engine `program` has the `kind` resource `name`, and fails when it does but
/// its `label` doesn't name the run `id`.
pub fn owned(program: &str, label: &str, id: &str, kind: &str, name: &str) -> Result<bool, String> {
    let out = engine(program, &[kind, "exists", name])?;
    if out.status.code() == Some(1) {
        return Ok(false);
    }
    if !out.status.success() {
        return Err(format!(
            "{program} {kind} exists {name} ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let out = engine(program, &[kind, "inspect", name])?;
    if !out.status.success() {
        return Err(format!(
            "{program} {kind} inspect {name} ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let data: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let labels = match kind {
        "network" => &data[0]["labels"],
        "image" | "container" => &data[0]["Config"]["Labels"],
        _ => &data[0]["Labels"],
    };
    if labels[label] != id {
        return Err(format!(
            "refusing to remove or adopt {name}: ownership label mismatch"
        ));
    }
    Ok(true)
}

/// Fails unless `dir` is a directory that no symbolic link or junction redirects.
pub fn check_dir(dir: &Path) -> Result<(), String> {
    let local = dir
        .symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_dir())
        && dir.canonicalize().is_ok_and(|real| real == dir);
    if !local {
        return Err(format!(
            "run storage must be a worktree-local directory: {}",
            dir.display()
        ));
    }
    Ok(())
}

/// The run storage, `target/hermetic`, of the worktree at the canonical path `root`, created
/// when `create` is set, after checking that `target` and `target/hermetic` are worktree-local
/// directories.
pub fn storage(root: &Path, create: bool) -> Result<PathBuf, String> {
    let mut dir = root.to_owned();
    for component in ["target", "hermetic"] {
        dir.push(component);
        if create {
            match fs::create_dir(&dir) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                result => result.map_err(|e| format!("{}: {e}", dir.display()))?,
            }
        }
        check_dir(&dir)?;
    }
    Ok(dir)
}
