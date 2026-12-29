//! Reads the revisions and the changed paths from Git.

use std::process::Command;

/// One changed path between two revisions.
#[derive(Debug)]
pub struct Change {
    /// The path relative to the repository root, with `/` separators.
    pub path: String,
    /// What happened to it: added, modified, deleted, or changed type.
    pub status: &'static str,
}

/// Runs Git in the current directory. Returns its standard output when it succeeds, and
/// otherwise `unexplained` or, when Git explained the failure, Git's own message.
fn run(args: &[&str], unexplained: impl FnOnce() -> String) -> Result<Vec<u8>, String> {
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        Ok(out.stdout)
    } else if stderr.trim().is_empty() {
        Err(unexplained())
    } else {
        Err(format!("git {}: {}", args.join(" "), stderr.trim()))
    }
}

/// Runs Git in the current directory and returns its standard output.
fn git(args: &[&str]) -> Result<Vec<u8>, String> {
    run(args, || format!("git {} failed", args.join(" ")))
}

/// Resolves a revision to its full commit identifier.
pub fn commit(revision: &str) -> Result<String, String> {
    if revision.starts_with('-') {
        return Err(format!("`{revision}` isn't a revision"));
    }
    let spec = format!("{revision}^{{commit}}");
    let out = run(&["rev-parse", "--verify", "--quiet", &spec], || {
        format!("`{revision}` isn't a commit in this repository")
    })?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// The best common ancestor of two commits, so a branch's review excludes changes its base made
/// after the branch started.
pub fn merge_base(base: &str, head: &str) -> Result<String, String> {
    let out = run(&["merge-base", base, head], || {
        "the base and head have no common ancestor".to_owned()
    })?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// Returns `commit` when it's in the history of `head`, so a named base can stand for where
/// `head` started.
pub fn ancestor(commit: &str, head: &str) -> Result<String, String> {
    let out = Command::new("git")
        .args(["merge-base", "--is-ancestor", commit, head])
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if out.status.success() {
        Ok(commit.to_owned())
    } else {
        Err(format!("`{commit}` isn't in the history of `{head}`"))
    }
}

/// Every path that differs between two commits. A renamed file is a deleted path and an added
/// path, so each name is classified on its own.
pub fn changes(from: &str, to: &str) -> Result<Vec<Change>, String> {
    let out = git(&[
        "diff",
        "--no-renames",
        "--no-relative",
        "--no-ext-diff",
        "--name-status",
        "-z",
        from,
        to,
        "--",
    ])?;
    let fields: Vec<String> = fields(&out);
    let mut changes = Vec::new();
    for pair in fields.chunks(2) {
        let [status, path] = pair else {
            return Err("git diff printed an incomplete entry".to_owned());
        };
        let status = match status.chars().next() {
            Some('A') => "added",
            Some('D') => "deleted",
            Some('M') => "modified",
            Some('T') => "type changed",
            _ => "changed",
        };
        changes.push(Change {
            path: path.clone(),
            status,
        });
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(changes)
}

/// The paths a fix changed between a branch's earlier head and its later head.
///
/// The earlier branch's own change, from `old_from` (its merge base with the target) to
/// `old_head`, is applied to `new_from`, the later head's merge base. That is what the later head
/// would be if the fix had changed nothing. A path is in the fix when the later head differs from
/// that result at the path, or when applying the change conflicts there. Changes that came from
/// the target through a rebase or a merge are in `new_from`, so they match on both sides, and
/// the position of every changed line counts. A path where the apply conflicts has the status
/// `conflicted`, even when the later head also changed it, and never counts as a test or
/// documentation update.
pub fn fix_changes(
    old_from: &str,
    old_head: &str,
    new_from: &str,
    new_head: &str,
) -> Result<Vec<Change>, String> {
    let out = Command::new("git")
        .args(["merge-tree", "--write-tree", "--name-only", "-z"])
        .arg(format!("--merge-base={old_from}"))
        .args([new_from, old_head])
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    let conflict = out.status.code() == Some(1);
    if !out.status.success() && !conflict {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git merge-tree: {}", stderr.trim()));
    }
    let mut parts = out.stdout.split(|byte| *byte == 0);
    let tree = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    let conflicted: Vec<String> = if conflict {
        parts
            .take_while(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect()
    } else {
        Vec::new()
    };
    let mut fixed = changes(&tree, new_head)?;
    for path in conflicted {
        match fixed.iter_mut().find(|change| change.path == path) {
            Some(change) => change.status = "conflicted",
            None => fixed.push(Change {
                path,
                status: "conflicted",
            }),
        }
    }
    fixed.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(fixed)
}

/// Every file in a commit, relative to the repository root.
pub fn files(commit: &str) -> Result<Vec<String>, String> {
    let out = git(&["ls-tree", "-r", "--full-tree", "--name-only", "-z", commit])?;
    Ok(fields(&out))
}

/// Splits NUL-separated output into its fields.
fn fields(out: &[u8]) -> Vec<String> {
    out.split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .map(|field| String::from_utf8_lossy(field).into_owned())
        .collect()
}
