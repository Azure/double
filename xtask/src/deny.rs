//! Runs `cargo deny check licenses bans sources advisories` with the
//! workspace's `deny.toml` and prints the commit of each advisory database the
//! check reads.
//!
//! The check never fetches. It reads the advisory database already on disk, and
//! the printed commit records which advisories the run checked. The task reads
//! each database's commit before and after the check. cargo-deny never loads a
//! database while a cargo-deny fetch is changing it, so when both reads return
//! the same commit, the check loaded that commit. When a commit changes, the
//! task runs the check again.

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{self, Path, PathBuf};
use std::process::Command;

use crate::{cargo, succeeded, workspace_root};

const CHECKS: [&str; 4] = ["licenses", "bans", "sources", "advisories"];

/// How many times the task runs the check before it gives up on an advisory
/// database that changes during every run.
const ATTEMPTS: usize = 3;

/// The debug message cargo-deny logs for each advisory database it opens
/// without fetching.
const OPENING_DATABASE: &str = "Opening advisory database at '";

/// Checks the dependency policy for the workspace, or for the manifest named
/// by `--manifest-path`.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, the advisory database is
/// missing or changes during every attempt, cargo-deny or Git can't run, or
/// the check finds a violation.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let root = workspace_root();
    let manifest = manifest_path(args)?.unwrap_or_else(|| root.join("Cargo.toml"));
    check(root, &manifest)
}

pub(crate) fn check(root: &Path, manifest: &Path) -> Result<(), Box<dyn Error>> {
    // The command runs in the manifest's directory, so a relative path would
    // no longer name the manifest there.
    let manifest = path::absolute(manifest)?;
    let directory = manifest
        .parent()
        .ok_or("the manifest path has no parent directory")?;
    let deny = || cargo_deny(&manifest, directory, &root.join("deny.toml"));

    let opened = deny()
        .args(["--log-level", "debug", "check", "advisories"])
        .output()?;
    let log = String::from_utf8_lossy(&opened.stderr);
    let databases = opened_databases(&log);
    if databases.is_empty() {
        return Err(format!("cargo-deny didn't open an advisory database:\n{log}").into());
    }
    for database in &databases {
        if !database.is_dir() {
            return Err(format!(
                "advisory database not found at {}; run cargo deny fetch db",
                database.display()
            )
            .into());
        }
    }

    for attempt in 1..=ATTEMPTS {
        let before = head_commits(&databases)?;
        let status = deny().arg("check").args(CHECKS).status()?;
        if head_commits(&databases)? != before {
            if attempt < ATTEMPTS {
                writeln!(
                    io::stderr(),
                    "The advisory database changed during the check, so the check runs again."
                )?;
            }
            continue;
        }
        let mut out = io::stdout();
        for commit in before {
            writeln!(out, "Advisory database commit: {commit}")?;
        }
        return if status.success() {
            Ok(())
        } else {
            Err(format!("cargo deny check failed with {status}").into())
        };
    }
    Err(format!(
        "the advisory database changed during each of {ATTEMPTS} checks; run the task again after the fetch finishes"
    )
    .into())
}

fn manifest_path(
    args: impl IntoIterator<Item = OsString>,
) -> Result<Option<PathBuf>, Box<dyn Error>> {
    let mut args = args.into_iter();
    match (args.next(), args.next(), args.next()) {
        (None, _, _) => Ok(None),
        (Some(flag), Some(path), None) if flag == "--manifest-path" => {
            Ok(Some(PathBuf::from(path)))
        }
        _ => Err("Usage: cargo xtask deny [--manifest-path <Cargo.toml>]".into()),
    }
}

/// Builds a cargo-deny command for `manifest` that runs in `directory`, so the
/// Cargo configuration beside the manifest applies. The task reads cargo-deny's
/// log, so the command turns off colors even when `CARGO_TERM_COLOR` asks for them.
fn cargo_deny(manifest: &Path, directory: &Path, config: &Path) -> Command {
    let mut command = Command::new(cargo());
    command
        .args([
            "deny",
            "--offline",
            "--locked",
            "--color",
            "never",
            "--manifest-path",
        ])
        .arg(manifest)
        .arg("--config")
        .arg(config)
        .current_dir(directory);
    command
}

fn opened_databases(log: &str) -> Vec<PathBuf> {
    log.lines()
        .filter_map(|line| line.split_once(OPENING_DATABASE))
        .filter_map(|(_, rest)| rest.strip_suffix('\''))
        .map(PathBuf::from)
        .collect()
}

fn head_commits(databases: &[PathBuf]) -> Result<Vec<String>, Box<dyn Error>> {
    databases
        .iter()
        .map(|database| head_commit(database))
        .collect()
}

fn head_commit(database: &Path) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(database)
        .args(["rev-parse", "HEAD"])
        .output()?;
    Ok(succeeded(output, "git rev-parse HEAD")?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opened_database_paths_come_from_the_debug_log() {
        let log = "\
2026-01-01 00:00:00 [INFO] using config from deny.toml
2026-01-01 00:00:00 [DEBUG] Opening advisory database at '/home/dev/.cargo/advisory-dbs/advisory-db-3157b0e258782691'
2026-01-01 00:00:00 [DEBUG] loading advisory database from /home/dev/.cargo/advisory-dbs/advisory-db-3157b0e258782691
";

        assert_eq!(
            opened_databases(log),
            [PathBuf::from(
                "/home/dev/.cargo/advisory-dbs/advisory-db-3157b0e258782691"
            )]
        );
    }

    #[test]
    fn only_a_manifest_path_is_accepted() {
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();

        assert_eq!(manifest_path(args(&[])).unwrap(), None);
        assert_eq!(
            manifest_path(args(&["--manifest-path", "fixture/Cargo.toml"])).unwrap(),
            Some(PathBuf::from("fixture/Cargo.toml"))
        );
        manifest_path(args(&["--manifest-path"])).unwrap_err();
        manifest_path(args(&["fixture/Cargo.toml"])).unwrap_err();
    }
}
