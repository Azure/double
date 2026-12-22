//! The check for a new target base that a run in progress takes to pick up newer prompts and
//! checks. The update must descend from the run's recorded target base and change only the files
//! the procedure for a run in progress names, so a run never takes other work as its base.

use crate::{Defect, crates, defect, late};
use std::path::Path;
use std::process::{Command, Stdio};

/// The paths an update may change: the factory's workflows, schemas, prompts, and checks, and
/// the files outside `factory/` that the checks read or build with.
const ALLOWED: [&str; 11] = [
    "factory/workflows/",
    "factory/schemas/",
    "factory/prompts/",
    "factory/checks/",
    "docs/design/ambient-conditions.md",
    "docs/services/services.yaml",
    "crates/azure-double-service-registry/",
    "crates/azure-double-markdown/",
    "crates/azure-double-cloud/",
    "Cargo.toml",
    "Cargo.lock",
];

/// Whether an update may change `path`.
fn allowed(path: &str) -> bool {
    ALLOWED.iter().any(|entry| {
        if entry.ends_with('/') {
            path.starts_with(entry)
        } else {
            path == *entry
        }
    })
}

/// The first line of a target-base text, blank lines aside.
fn first_line(text: &str) -> &str {
    text.trim().lines().next().unwrap_or_default().trim_end()
}

/// Whether `name` is a full SHA-1 or SHA-256 commit ID, as Git prints it.
fn full_id(name: &str) -> bool {
    let hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    matches!(name.len(), 40 | 64) && name.bytes().all(hex)
}

/// Whether `from` is an ancestor of `to`, or the same commit: Git's `merge-base --is-ancestor`
/// exits 1 for a commit that isn't, and any other failure is an error.
fn descends(root: &Path, from: &str, to: &str) -> Result<bool, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", from, to])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "git merge-base --is-ancestor {from} {to} exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// Defects for taking the commit that the target-base text `to` names in place of the one `from`
/// names, in the repository at `root`. Each must name its commit by the commit's own full ID: a
/// branch name resolves to wherever the branch is now, which may already hold the update, and an
/// annotated tag's ID, which Git peels to the commit it tags, isn't a commit's.
pub(crate) fn check(root: &Path, from: &str, to: &str) -> Result<Vec<Defect>, String> {
    let names = [("--from", first_line(from)), ("--to", first_line(to))];
    let not_commit =
        |flag: &str, name: &str| defect("target-base-not-commit", format!("{flag}: {name}"));
    let symbolic: Vec<Defect> = names
        .iter()
        .filter(|(_, name)| !full_id(name))
        .map(|&(flag, name)| not_commit(flag, name))
        .collect();
    if !symbolic.is_empty() {
        return Ok(symbolic);
    }
    let resolve = |text: &str| crates::start(root, text);
    let (from, to) = match (resolve(from), resolve(to)) {
        (Ok(from), Ok(to)) => (from, to),
        (from, to) => {
            let errors = [from.err(), to.err()].into_iter().flatten();
            let unresolved = |error: String| defect("target-base-unresolved", error);
            return Ok(errors.map(unresolved).collect());
        }
    };
    let peeled: Vec<Defect> = names
        .iter()
        .zip([&from, &to])
        .filter(|((_, name), commit)| *name != commit.as_str())
        .map(|(&(flag, name), _)| not_commit(flag, name))
        .collect();
    if !peeled.is_empty() {
        return Ok(peeled);
    }
    if !descends(root, &from, &to)? {
        let detail = format!("{to} doesn't descend from the run's target base {from}");
        return Ok(vec![defect("update-not-descendant", detail)]);
    }
    let mut defects = Vec::new();
    for path in late::changed(root, &from, &to)? {
        if !allowed(&path) {
            defects.push(defect("path-not-factory", path));
        }
    }
    Ok(defects)
}

#[cfg(test)]
mod tests {
    use super::{allowed, descends};
    use std::process::Command;

    #[test]
    fn only_the_listed_files_and_folders_are_allowed() {
        assert!(allowed("factory/prompts/service-build/build-the-fake.md"));
        assert!(allowed("Cargo.lock"));
        assert!(!allowed("factory/runner/src/main.rs"));
        assert!(!allowed("Cargo.toml.orig"));
        assert!(!allowed("crates/azure-double-cloud-extra/src/lib.rs"));
    }

    /// A commit that isn't an ancestor is a finding, and a Git failure, such as an object the
    /// repository doesn't have, is an error rather than one.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test repository must sit outside every checkout"
    )]
    fn a_git_error_is_not_a_missing_ancestor() {
        let root = std::env::temp_dir().join(format!("factory-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "--quiet"]);
        let mut commits = Vec::new();
        for message in ["First", "Second"] {
            git(&["commit", "--quiet", "--allow-empty", "-m", message]);
            commits.push(git(&["rev-parse", "HEAD"]));
        }
        let (first, second) = (&commits[0], &commits[1]);
        assert_eq!(descends(&root, first, second), Ok(true));
        assert_eq!(descends(&root, second, first), Ok(false));
        descends(&root, &"0".repeat(40), second).unwrap_err();
        let _ = std::fs::remove_dir_all(&root);
    }
}
