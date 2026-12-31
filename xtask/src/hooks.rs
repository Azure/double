//! Turns on the repository's Git hooks for the current clone, as `cargo xtask hooks`.
//!
//! Git can't take this setting from a repository, so a contributor or an agent runs the task once
//! for each clone. The task sets `core.hooksPath` in the clone's own configuration, which its
//! linked worktrees share. Git resolves the relative path in each worktree. The task changes
//! nothing when a hook path or a hook is already there, because replacing it would turn off a
//! hook that someone chose.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::succeeded;

/// The value of `core.hooksPath` that turns on the repository's hooks.
const HOOKS: &str = ".githooks";

/// Turns on the hooks of the repository that contains the current directory.
///
/// # Errors
///
/// Returns the usage when the task gets an argument. Returns an error that leaves the
/// configuration as it was when another hook path or hook is in use, or when Git fails.
pub fn run(mut args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    if args.next().is_some() {
        return Err("Usage: cargo xtask hooks".into());
    }
    let root = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
    let hook = root.join(HOOKS).join("pre-commit");
    if !hook.is_file() {
        return Err(format!("This repository has no {HOOKS}/pre-commit hook.").into());
    }
    let mut report = io::stdout();
    if let Some(current) = hooks_path()? {
        if own_directory(&current) {
            writeln!(report, "The pre-commit hook is already on.")?;
            return Ok(());
        }
        if a_worktree_directory(&root.join(&current))? {
            writeln!(report, "{}", one_checkout(&current))?;
            return Ok(());
        }
        return Err(left_off(&format!(
            "core.hooksPath is already set to {current}"
        )));
    }
    let directory = PathBuf::from(git(&["rev-parse", "--git-path", "hooks"])?);
    if let Some(existing) = installed_hook(&directory)? {
        return Err(left_off(&format!(
            "Setting core.hooksPath would turn off the hook {}",
            existing.display()
        )));
    }
    git(&["config", "--local", "core.hooksPath", HOOKS])?;
    writeln!(
        report,
        "The pre-commit hook is on for this clone and its worktrees."
    )?;
    Ok(())
}

/// Whether `value` is the relative path that Git resolves to each worktree's own hook directory.
fn own_directory(value: &str) -> bool {
    Path::new(value)
        .components()
        .filter(|component| *component != Component::CurDir)
        .eq(Path::new(HOOKS).components())
}

/// Whether `directory` is the hook directory of one of this clone's worktrees, with the hook in
/// it.
fn a_worktree_directory(directory: &Path) -> Result<bool, Box<dyn Error>> {
    let worktrees = git(&["worktree", "list", "--porcelain"])?;
    Ok(worktrees
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(|worktree| Path::new(worktree).join(HOOKS))
        .any(|hooks| hooks.join("pre-commit").is_file() && same_directory(directory, &hooks)))
}

/// The message for a hook path that names one checkout's directory, which the task keeps.
fn one_checkout(current: &str) -> String {
    format!(
        "The pre-commit hook is already on.\n\
         core.hooksPath is {current}, which names one checkout's directory. So this clone and its \
         linked worktrees all run the hook there, not each worktree's own copy. The task kept the \
         setting. For each worktree to run its own hook, run:\n  \
         git config --local core.hooksPath {HOOKS}"
    )
}

/// The error for a clone whose configuration the task leaves as it is. A global hook serves
/// every repository, and another repository's `.githooks/pre-commit` is someone else's code. So
/// the line to add runs the hook only in this clone and its worktrees.
fn left_off(reason: &str) -> Box<dyn Error> {
    let common = match git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]) {
        Ok(common) => common,
        Err(error) => return error,
    };
    // An older Git prints the option back, and the line would then match other repositories.
    if !Path::new(&common).is_absolute() {
        return format!("{reason}.\nThe task changed nothing. It needs Git 2.31 or later.").into();
    }
    // The directory that Git takes hooks from now, which holds or will hold `pre-commit`.
    let directory = match git(&["rev-parse", "--path-format=absolute", "--git-path", "hooks"]) {
        Ok(directory) => directory,
        Err(error) => return error,
    };
    let common = shell_quoted(&common);
    format!(
        "{reason}.\nThe task changed nothing, so it didn't turn on the pre-commit hook of this \
         repository.\n\
         To keep your hooks, add this line to the shell script `pre-commit` in {directory}:\n  \
         h=\"$(git rev-parse --show-toplevel)/{HOOKS}/pre-commit\"; \
         [ \"$(git rev-parse --path-format=absolute --git-common-dir)\" != {common} ] \
         || [ ! -f \"$h\" ] || sh \"$h\"\n\
         If there is no such file, create it with `#!/bin/sh` as its first line and make it \
         executable. Leave the other hooks there as they are.\n\
         The line runs the hook only in this clone and its worktrees. Its exit status must stop \
         the commit, so make it the last command of your hook or add `|| exit` after it.\n\
         To use only the hooks of this repository in this clone, run:\n  \
         git config --local core.hooksPath {HOOKS}"
    )
    .into()
}

/// `text` as one word of a POSIX shell, in which no character is special.
pub(crate) fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Whether both paths exist and name one directory, however each is written.
fn same_directory(left: &Path, right: &Path) -> bool {
    matches!((left.canonicalize(), right.canonicalize()), (Ok(left), Ok(right)) if left == right)
}

/// The `core.hooksPath` that Git uses here, from any configuration file, or none when unset.
fn hooks_path() -> Result<Option<String>, Box<dyn Error>> {
    let output = Command::new("git")
        .args(["config", "--type=path", "--get", "core.hooksPath"])
        .output()?;
    // Git exits with status 1 for a setting that no file holds.
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    let value = succeeded(output, "git config --get core.hooksPath")?;
    Ok(Some(value.trim_end_matches(['\r', '\n']).to_owned()))
}

/// A file in Git's default hook directory that Git can run as a hook.
fn installed_hook(directory: &Path) -> Result<Option<PathBuf>, Box<dyn Error>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let path = entry?.path();
        if runs(&path)? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Whether Git can run `path` as a hook. Git's samples, hidden files such as `.DS_Store`, and on
/// Unix a file that isn't executable never run.
fn runs(path: &Path) -> io::Result<bool> {
    let hidden = path
        .file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
    if hidden
        || path
            .extension()
            .is_some_and(|extension| extension == "sample")
    {
        return Ok(false);
    }
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        // A symbolic link to a missing file.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = true;
    Ok(metadata.is_file() && executable)
}

fn git(args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new("git").args(args).output()?;
    let value = succeeded(output, &format!("git {}", args.join(" ")))?;
    Ok(value.trim_end_matches(['\r', '\n']).to_owned())
}
