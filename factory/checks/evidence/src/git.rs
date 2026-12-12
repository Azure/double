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

/// Whether the history of `head`, both full commit IDs, contains `commit`.
pub(crate) fn contains(head: &str, commit: &str) -> Result<bool, String> {
    let args = ["merge-base", "--is-ancestor", commit, head];
    match run(&args)? {
        (Some(0), _) => Ok(true),
        (Some(1), _) => Ok(false),
        _ => Err(format!("git {} failed", args.join(" "))),
    }
}
