//! Checks rules about the repository's text content, as the `content` step of
//! `cargo xtask lint`, or as `cargo xtask lint --staged` before a commit.
//!
//! The full check lists every file that Git tracks and reads, from the working
//! tree, each one that a rule covers. The staged check lists only the files
//! staged for the next commit and reads them from the index, so unstaged edits
//! don't change its result. Both read the repository that contains the current
//! directory, and neither uses the network.

mod changelog;
mod final_newline;
mod wording;

use std::collections::HashSet;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    // The rules and their findings name files as text, so they skip a path
    // that isn't UTF-8.
    let paths: Vec<String> = paths(root, scope)?
        .into_iter()
        .filter_map(|path| String::from_utf8(path).ok())
        .collect();
    let editorconfig = read(root, scope, final_newline::EDITORCONFIG)?.unwrap_or_default();
    let sections = final_newline::sections(&String::from_utf8_lossy(&editorconfig))?;
    let exempt = exempt(root, scope, &paths)?;
    let mut findings = Vec::new();
    let mut changelog_read = false;
    for path in &paths {
        let newline = final_newline::required(&sections, path) && !exempt.contains(path);
        let is_changelog = path == changelog::PATH;
        let documentation = wording::applies(path);
        if !newline && !is_changelog && !documentation {
            continue;
        }
        let Some(bytes) = read(root, scope, path)? else {
            continue;
        };
        if newline {
            findings.extend(final_newline::check(path, &bytes));
        }
        let text = String::from_utf8_lossy(&bytes);
        if is_changelog {
            changelog_read = true;
            findings.extend(changelog::check(path, &text, scope));
        }
        if documentation {
            findings.extend(wording::check(path, &text));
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

/// Returns the paths that the final newline rule skips: binary files
/// (`-text`), byte-for-byte copies (`-whitespace`), and generated files
/// (`linguist-generated`).
fn exempt(root: &Path, scope: Scope, paths: &[String]) -> Result<HashSet<String>, Box<dyn Error>> {
    let mut command = git(root);
    command.arg("check-attr").arg("-z").arg("--stdin");
    if scope == Scope::Staged {
        command.arg("--cached");
    }
    let mut child = command
        .args(["text", "whitespace", "linguist-generated"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("git check-attr has no standard input")?;
    let input = paths.join("\0");
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output()?;
    writer
        .join()
        .map_err(|panic| format!("writing to git check-attr panicked: {panic:?}"))??;
    let text = succeeded(output, "git check-attr")?;
    let fields: Vec<&str> = text.split('\0').collect();
    Ok(fields
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|[_, attribute, value]| {
            matches!(
                (*attribute, *value),
                ("text" | "whitespace", "unset") | ("linguist-generated", "set" | "true")
            )
        })
        .map(|[path, _, _]| (*path).to_owned())
        .collect())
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
            "--diff-filter=ACMRT",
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

/// Reads a regular file, or returns `None` when the working tree or the index
/// doesn't have it, or has a symbolic link or a submodule at its path.
fn read(root: &Path, scope: Scope, path: &str) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    match scope {
        Scope::Tree => {
            let file = root.join(path);
            match fs::symlink_metadata(&file) {
                Ok(metadata) if !metadata.is_file() => return Ok(None),
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(format!("could not read {path}: {error}").into()),
                Ok(_) => {}
            }
            fs::read(&file)
                .map(Some)
                .map_err(|error| format!("could not read {path}: {error}").into())
        }
        Scope::Staged => {
            // Each entry is `<mode> <object> <stage>\t<path>`; none means the
            // index doesn't have the file, and a Git failure is an error.
            let entry = git(root)
                .args(["ls-files", "--stage", "-z", "--"])
                .arg(format!(":(literal){path}"))
                .output()?;
            let entry = succeeded(entry, &format!("git ls-files --stage -- {path}"))?;
            let mut fields = entry.split(' ');
            let (Some(mode), Some(blob)) = (fields.next(), fields.next()) else {
                return Ok(None);
            };
            if !mode.starts_with("100") {
                return Ok(None);
            }
            let output = git(root).args(["cat-file", "blob", blob]).output()?;
            if output.status.success() {
                Ok(Some(output.stdout))
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Err(format!(
                    "git cat-file blob :{path} failed with {}:\n{stderr}",
                    output.status
                )
                .into())
            }
        }
    }
}
