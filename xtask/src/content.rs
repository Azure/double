//! Checks rules about the repository's text content, as the `content` step of
//! `cargo xtask lint`, or as `cargo xtask lint --staged` before a commit.
//!
//! The full check lists every file that Git tracks and reads, from the working
//! tree, each one that a rule covers. The staged check lists only the files
//! staged for the next commit and reads them from the index, so unstaged edits
//! don't change its result. Both read the repository that contains the current
//! directory, and neither uses the network.

mod changelog;

use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::succeeded;

const USAGE: &str = "Usage: cargo xtask lint-content [--staged]";

/// Which files the rules read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Every tracked file, as the working tree holds it.
    Tree,
    /// Each file staged for the next commit, as the index holds it.
    Staged,
}

/// One problem that a rule found in a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    path: String,
    /// The line the problem is on, counted from 1, or 0 for the whole file.
    line: usize,
    message: String,
    /// Whether the problem is reported without failing the check.
    warning: bool,
}

impl Finding {
    fn error(path: &str, line: usize, message: impl Into<String>) -> Self {
        Self {
            path: path.to_owned(),
            line,
            message: message.into(),
            warning: false,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = if self.warning { "warning" } else { "error" };
        if self.line == 0 {
            write!(f, "{level}: {}: {}", self.path, self.message)
        } else {
            write!(f, "{level}: {}:{}: {}", self.path, self.line, self.message)
        }
    }
}

/// Checks the content of every tracked file, or with `--staged`, of each
/// staged file.
///
/// # Errors
///
/// Returns an error when an argument is unknown, Git can't list or read the
/// files, or a rule finds a problem that isn't a warning.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let scope = match (args.next(), args.next()) {
        (None, None) => Scope::Tree,
        (Some(flag), None) if flag == "--staged" => Scope::Staged,
        _ => return Err(USAGE.into()),
    };
    report(&repository()?, scope, &mut io::stdout())
}

/// Prints every finding and a summary line, and fails when any finding is an
/// error.
fn report(root: &Path, scope: Scope, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let findings = check(root, scope)?;
    for finding in &findings {
        writeln!(out, "{finding}")?;
    }
    let errors = findings.iter().filter(|finding| !finding.warning).count();
    let warnings = findings.len() - errors;
    let files = match scope {
        Scope::Tree => "tracked",
        Scope::Staged => "staged",
    };
    if errors == 0 {
        writeln!(
            out,
            "The {files} files pass the content rules, with {}.",
            count(warnings, "warning")
        )?;
        Ok(())
    } else {
        Err(format!(
            "The {files} files break the content rules in {}.",
            count(errors, "place")
        )
        .into())
    }
}

fn count(number: usize, noun: &str) -> String {
    if number == 1 {
        format!("1 {noun}")
    } else {
        format!("{number} {noun}s")
    }
}

/// Runs every rule on the files that `scope` selects in the repository at
/// `root`. The full check also fails when the changelog is missing.
fn check(root: &Path, scope: Scope) -> Result<Vec<Finding>, Box<dyn Error>> {
    let mut findings = Vec::new();
    let mut changelog_read = false;
    for path in paths(root, scope)? {
        if path == changelog::PATH.as_bytes() {
            let Some(bytes) = read(root, scope, changelog::PATH)? else {
                continue;
            };
            changelog_read = true;
            let text = String::from_utf8_lossy(&bytes);
            findings.extend(changelog::check(changelog::PATH, &text, scope));
        }
    }
    if scope == Scope::Tree && !changelog_read {
        findings.push(Finding::error(
            changelog::PATH,
            0,
            "The file is missing. Restore it.",
        ));
    }
    Ok(findings)
}

/// Returns the top directory of the repository that contains the current
/// directory.
fn repository() -> Result<PathBuf, Box<dyn Error>> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    Ok(PathBuf::from(
        succeeded(output, "git rev-parse --show-toplevel")?.trim_end(),
    ))
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root);
    command
}

/// Lists the selected files by their paths from the repository root. The paths
/// stay bytes, because Git allows a name that isn't UTF-8.
fn paths(root: &Path, scope: Scope) -> Result<Vec<Vec<u8>>, Box<dyn Error>> {
    let args: &[&str] = match scope {
        Scope::Tree => &["ls-files", "-z"],
        Scope::Staged => &[
            "diff",
            "--cached",
            "--name-only",
            "-z",
            "--diff-filter=ACMR",
        ],
    };
    let output = git(root).args(args).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "git {} failed with {}:\n{stderr}",
            args.join(" "),
            output.status
        )
        .into());
    }
    Ok(output
        .stdout
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}

/// Reads a selected file, or returns `None` for a tracked file that the working
/// tree no longer has.
fn read(root: &Path, scope: Scope, path: &str) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    match scope {
        Scope::Tree => match fs::read(root.join(path)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("could not read {path}: {error}").into()),
        },
        Scope::Staged => {
            let output = git(root).arg("show").arg(format!(":{path}")).output()?;
            if output.status.success() {
                Ok(Some(output.stdout))
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Err(format!("git show :{path} failed with {}:\n{stderr}", output.status).into())
            }
        }
    }
}
