//! A run's own repository: a clone that holds the run's target base and nothing else.
//!
//! Worktrees of one repository share its object store and its refs, so an agent in one run's
//! worktree can read another run's branches with `git log`, `git show`, and `git cherry-pick`,
//! and reuse work the run was never given. The clone made here is a new repository, filled by a
//! fetch of the base commit alone: it holds only the objects that base reaches, so another
//! run's commit isn't there to find by branch name or by ID. It has no remote and records no
//! path to the source, so an agent finds no other run's commit through it. This isn't a
//! file-system boundary: an agent that knows the source's path on disk can still fetch from
//! it. The run's work stays on its own branch, which the operator fetches from the clone into
//! the source repository when the run's result is published.
//!
//! [`require_isolated`] holds `runner start` to the same shape, and [`scrub`] keeps the
//! environment from pointing a launched command at a different repository than the one it
//! approved.
use std::{
    collections::HashSet,
    fs,
    path::Path,
    process::{Command, Stdio},
};

/// The variables that point Git at a repository other than the one a command names.
const REDIRECTS: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// What Git prints when a directory is outside every repository.
const OUTSIDE: &str = "not a git repository";

const REMEDY: &str = "create the run's directory with `runner isolate --source REPO --base COMMIT --branch NAME --dir DIR`, outside every Git repository";

/// Removes from `command`'s environment the variables that redirect Git, so the repository a
/// step, check, or dispatch program finds is the one in its working directory.
pub(crate) fn scrub(command: &mut Command) -> &mut Command {
    for name in REDIRECTS {
        command.env_remove(name);
    }
    command
}

/// The full ID of `commit` in the Git repository at `dir`.
pub(crate) fn resolve(dir: &Path, commit: &str) -> Result<String, String> {
    let unknown = |why: &str| {
        let why = if why.is_empty() {
            String::new()
        } else {
            format!(": {why}")
        };
        format!("`{commit}` is not a commit in `{}`{why}", dir.display())
    };
    if commit.starts_with('-') {
        return Err(unknown(""));
    }
    let mut command = Command::new("git");
    scrub(&mut command)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{commit}^{{commit}}"))
        .env("LC_ALL", "C")
        .current_dir(dir)
        .stdin(Stdio::null());
    let out = command
        .output()
        .map_err(|error| format!("can't run git in `{}`: {error}", dir.display()))?;
    let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() && !id.is_empty() {
        Ok(id)
    } else {
        Err(unknown(String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Creates the repository `dir`, which must not exist (the last directory is created exclusively)
/// and must be outside every Git repository,
/// with `base` from the repository `source` checked out on the new branch `branch`. Returns the
/// base's full ID.
pub(crate) fn isolate(
    source: &Path,
    base: &str,
    branch: &str,
    dir: &Path,
) -> Result<String, String> {
    if dir.exists() {
        return Err(format!("`{}` already exists", dir.display()));
    }
    let nearest = dir
        .ancestors()
        .skip(1)
        .find(|parent| parent.is_dir())
        .unwrap_or(Path::new("."));
    require_outside(nearest, dir)?;
    git(
        source,
        &["check-ref-format", &format!("refs/heads/{branch}")],
    )
    .map_err(|_refused| format!("`{branch}` is not a branch name"))?;
    let id = resolve(source, base)?;
    let from = std::path::absolute(source)
        .map_err(|error| format!("can't resolve `{}`: {error}", source.display()))?
        .display()
        .to_string();
    claim(dir)?;
    fill(&from, &id, branch, dir).inspect_err(|_| discard(dir))?;
    Ok(id)
}

/// Creates the missing parents of `dir`, then `dir` itself, so that only one caller can claim
/// `dir`: the final `create_dir` fails if the directory exists.
fn claim(dir: &Path) -> Result<(), String> {
    make_parents(dir)?;
    take(dir)
}

fn make_parents(dir: &Path) -> Result<(), String> {
    match dir.parent() {
        Some(parent) => fs::create_dir_all(parent)
            .map_err(|error| format!("can't create `{}`: {error}", parent.display())),
        None => Ok(()),
    }
}

fn take(dir: &Path) -> Result<(), String> {
    fs::create_dir(dir).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            format!("`{}` already exists", dir.display())
        } else {
            format!("can't create `{}`: {error}", dir.display())
        }
    })
}

/// Removes `dir`, which this call claimed. Parent directories stay, even when this call made
/// them and they are empty: a sibling call may have made its own parent just now and be about to
/// claim its destination in it, so removing one could fail that call.
fn discard(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

fn fill(from: &str, id: &str, branch: &str, dir: &Path) -> Result<(), String> {
    git(dir, &["init", "--quiet"])?;
    git(
        dir,
        &[
            "-c",
            "uploadpack.allowAnySHA1InWant=true",
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            from,
            id,
        ],
    )?;
    git(dir, &["checkout", "--quiet", "-b", branch, id])?;
    Ok(())
}

/// Fails unless `dir` is isolated, so the agents of the run that works in it find no other
/// run's commits through Git. It accepts a directory that Git says is outside every repository,
/// and a repository that passes every rule below; any other answer from Git refuses.
///
/// - Its objects and refs are its own: it isn't a linked worktree and has no alternates.
/// - It has no remote, and no ref beyond one local branch, so it holds no other run's branch.
/// - Every object in its store is reachable from that branch or the index. An object no ref
///   reaches, such as a commit left by a deleted branch or fetched by ID, is another run's work
///   that `git show` finds by ID. Comparing the store's object list with the reachable list is
///   exact and needs no knowledge of how the directory was made; any Git error refuses.
/// - The directory above the repository is outside every repository, so `git -C ..` reaches
///   nothing.
pub(crate) fn require_isolated(dir: &Path) -> Result<(), String> {
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(format!("`{}` is not a directory", dir.display())),
        Err(error) => return Err(format!("can't inspect `{}`: {error}", dir.display())),
    }
    let refuse = |why: &str| {
        format!(
            "`{}` {why}, so its agents could read other runs' commits; {REMEDY}",
            dir.display()
        )
    };
    let unknown = |error: String| {
        format!(
            "can't tell whether `{}` is isolated: {error}",
            dir.display()
        )
    };
    let args = [
        "rev-parse",
        "--absolute-git-dir",
        "--git-common-dir",
        "--show-toplevel",
    ];
    let Some(paths) = probe(dir, &args).map_err(unknown)? else {
        return Ok(());
    };
    let mut lines = paths.lines();
    let (Some(own), Some(common), Some(top)) = (lines.next(), lines.next(), lines.next()) else {
        return Err(unknown("git named no repository".to_owned()));
    };
    let common = dir.join(common);
    let same = matches!(
        (Path::new(own).canonicalize(), common.canonicalize()),
        (Ok(a), Ok(b)) if a == b
    );
    if !same {
        return Err(refuse(
            "is a linked worktree that shares its repository's objects and branches",
        ));
    }
    if common
        .join("objects")
        .join("info")
        .join("alternates")
        .exists()
    {
        return Err(refuse(
            "reads another repository's objects through alternates",
        ));
    }
    if !git(dir, &["remote"]).map_err(unknown)?.trim().is_empty() {
        return Err(refuse("has a remote"));
    }
    let refs = git(dir, &["for-each-ref", "--format=%(refname)"]).map_err(unknown)?;
    let refs: Vec<&str> = refs.lines().collect();
    if refs.len() > 1 || refs.iter().any(|name| !name.starts_with("refs/heads/")) {
        return Err(refuse("has refs beyond one local branch"));
    }
    require_no_stray_objects(dir)
        .map_err(&unknown)?
        .map_or(Ok(()), |extra| {
            Err(refuse(&format!(
                "holds objects no ref reaches, such as {extra}"
            )))
        })?;
    match Path::new(top).parent() {
        Some(parent) => require_outside(parent, dir),
        None => Ok(()),
    }
}

/// The first object in the store of the repository at `dir` that no ref or index entry reaches,
/// or `None` when every object is reachable.
fn require_no_stray_objects(dir: &Path) -> Result<Option<String>, String> {
    let all = git(
        dir,
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ],
    )?;
    let reachable = git(
        dir,
        &["rev-list", "--objects", "--all", "--indexed-objects"],
    )?;
    let reachable: HashSet<&str> = reachable
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    Ok(all
        .lines()
        .find(|id| !reachable.contains(id.trim()))
        .map(str::to_owned))
}

/// Fails when `above`, the directory that holds `dir`, is inside a Git repository.
fn require_outside(above: &Path, dir: &Path) -> Result<(), String> {
    match probe(above, &["rev-parse", "--git-dir"]) {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(format!(
            "`{}` is inside a Git repository, so an agent could reach it with `git -C ..`; {REMEDY}",
            dir.display()
        )),
        Err(error) => Err(format!(
            "can't tell whether `{}` is inside a Git repository: {error}",
            above.display()
        )),
    }
}

/// Git's output for `args` in `dir`, or `None` when Git says `dir` is outside every repository.
fn probe(dir: &Path, args: &[&str]) -> Result<Option<String>, String> {
    match git(dir, args) {
        Ok(out) => Ok(Some(out)),
        Err(error) if error.contains(OUTSIDE) => Ok(None),
        Err(error) => Err(error),
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    scrub(&mut command)
        .args(args)
        .env("LC_ALL", "C")
        .current_dir(dir)
        .stdin(Stdio::null());
    let out = command
        .output()
        .map_err(|error| format!("can't run git in `{}`: {error}", dir.display()))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(format!(
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(
        clippy::disallowed_methods,
        reason = "the test owns its scratch directory"
    )]
    fn scratch(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("isolate-unit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    /// A failed call removes only its own destination, even when its sibling has made their
    /// shared parent and not yet claimed its destination there.
    #[test]
    fn a_failed_call_leaves_its_siblings_parent() {
        let root = scratch("siblings");
        let (failing, sibling) = (root.join("runs").join("one"), root.join("runs").join("two"));
        make_parents(&sibling).unwrap();
        claim(&failing).unwrap();
        discard(&failing);
        assert!(!failing.exists());
        assert!(root.join("runs").is_dir());
        take(&sibling).unwrap();
        assert!(sibling.is_dir());
        let _ = fs::remove_dir_all(&root);
    }
}
