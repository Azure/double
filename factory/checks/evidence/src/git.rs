//! Asks Git, in the current directory, which commits a pull request adds.

use std::process::{Command, Stdio};

/// Runs Git in the current directory and returns its exit code and standard output.
fn run(args: &[&str]) -> Result<(Option<i32>, String), String> {
    let out = Command::new("git")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    Ok((out.status.code(), stdout))
}

/// The full ID of the commit `revision` names, or `None` when it names no commit.
fn resolve(revision: &str) -> Result<Option<String>, String> {
    if revision.starts_with('-') {
        return Ok(None);
    }
    let spec = format!("{revision}^{{commit}}");
    let (code, id) = run(&["rev-parse", "--verify", "--quiet", &spec])?;
    Ok((code == Some(0) && !id.is_empty()).then_some(id))
}

/// The full ID of the commit `revision` names.
pub(crate) fn commit(revision: &str) -> Result<String, String> {
    resolve(revision)?.ok_or_else(|| format!("`{revision}` isn't a commit in this repository"))
}

/// Whether `commit` is the full ID of a commit in this repository.
pub(crate) fn exists(commit: &str) -> Result<bool, String> {
    Ok(resolve(commit)?.is_some_and(|id| id.eq_ignore_ascii_case(commit)))
}

/// The patch IDs, from `git patch-id --stable`, of the patches `git` prints with `args`: one for
/// each commit of a log, or one for a diff. Two patches with the same changes have the same ID,
/// whatever commit they're in.
pub(crate) fn patch_ids(args: &[&str]) -> Result<Vec<String>, String> {
    let mut patches = Command::new("git")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run git: {error}"))?;
    let input = patches
        .stdout
        .take()
        .ok_or_else(|| format!("cannot read git {}", args.join(" ")))?;
    let ids = Command::new("git")
        .args(["patch-id", "--stable"])
        .stdin(Stdio::from(input))
        .output()
        .map_err(|error| format!("cannot run git patch-id: {error}"))?;
    let status = patches
        .wait()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if !status.success() {
        return Err(format!("git {} failed", args.join(" ")));
    }
    if !ids.status.success() {
        return Err("git patch-id --stable failed".to_owned());
    }
    Ok(String::from_utf8_lossy(&ids.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect())
}

/// The best common ancestor of two commits, both full IDs, or `None` when they share no history.
pub(crate) fn merge_base(one: &str, other: &str) -> Result<Option<String>, String> {
    match run(&["merge-base", one, other])? {
        (Some(0), id) if !id.is_empty() => Ok(Some(id)),
        (Some(1), _) => Ok(None),
        _ => Err(format!("git merge-base {one} {other} failed")),
    }
}

/// Whether the history of `head`, both full commit IDs, contains `commit`.
pub(crate) fn contains(head: &str, commit: &str) -> Result<bool, String> {
    let args = ["merge-base", "--is-ancestor", commit, head];
    match run(&args)? {
        (Some(0), _) => Ok(true),
        (Some(1), _) => Ok(false),
        _ => Err(format!("git {} failed", args.join(" "))),
    }
}
