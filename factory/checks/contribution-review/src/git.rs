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
/// Each head is compared with its own merge base, so the branch's own changes are separated from
/// changes that came from the target branch, including changes brought in by a rebase or a
/// merge. A path is listed when the two heads differ at that path and the branch's own change to
/// it, as a patch without line numbers, differs between the two reviews. `old_from` and
/// `new_from` are the merge bases of the earlier and later heads.
pub fn fix_changes(
    old_from: &str,
    old_head: &str,
    new_from: &str,
    new_head: &str,
) -> Result<Vec<Change>, String> {
    let mut fixed = Vec::new();
    for change in changes(old_head, new_head)? {
        if own_patch(old_from, old_head, &change.path)?
            != own_patch(new_from, new_head, &change.path)?
        {
            fixed.push(change);
        }
    }
    Ok(fixed)
}

/// What a branch changed at one path since its merge base: the added and removed lines, without
/// line numbers or blob identifiers, so the same change at a different position or on a
/// different base reads the same. A binary file is represented by its new blob identifier.
fn own_patch(from: &str, head: &str, path: &str) -> Result<String, String> {
    let literal = format!(":(literal){path}");
    let out = git(&[
        "diff",
        "--no-renames",
        "--no-relative",
        "--no-ext-diff",
        "--unified=0",
        from,
        head,
        "--",
        &literal,
    ])?;
    let text = String::from_utf8_lossy(&out);
    let binary = text.lines().any(|line| line.starts_with("Binary files "));
    let mut body = String::new();
    for line in text.lines() {
        if line.starts_with("@@") || line.starts_with("diff --git") {
            continue;
        }
        if let Some(index) = line.strip_prefix("index ") {
            if binary {
                let blobs = index.split_whitespace().next().unwrap_or_default();
                body.push_str(blobs.rsplit("..").next().unwrap_or_default());
                body.push('\n');
            }
            continue;
        }
        body.push_str(line);
        body.push('\n');
    }
    Ok(body)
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
