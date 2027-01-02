//! Removes the linked worktrees whose pull request merged, as `cargo xtask worktrees clean`.
//!
//! The task reads the worktrees of the clone that contains the current directory and asks GitHub
//! whether a pull request from each one's branch merged into `Azure/double`. It removes a worktree
//! and its branch only when nothing in it would be lost: no uncommitted change, untracked file, or
//! ignored file other than build output, no operation in progress, no commit that the pull request
//! didn't have, and no open pull request that targets the branch. `cargo xtask watch` runs the
//! same cleanup while the watcher runs.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Deserialize;

use crate::gh::{self, REPOSITORY};
use crate::succeeded;

const USAGE: &str = "Usage: cargo xtask worktrees clean [--dry-run]";

/// The branch that every pull request targets in the end, which the task never removes.
const MAIN: &str = "main";

/// How long a watcher waits between two cleanups.
const INTERVAL: Duration = Duration::from_mins(10);

/// The ignored paths that builds make again, which a removal may delete: Cargo's `target` folder
/// at the root, the dev containers' build arguments, and the reports of `cargo xtask ai-scan`.
const BUILD_OUTPUT: [&str; 4] = [
    "target/",
    ".devcontainer/build-args",
    "samples/contoso-dotnet/.devcontainer/build-args",
    "portal/ai-scan-report/",
];

/// The ignored folders that tools fill on their own at any depth, which a removal may delete:
/// npm's packages and Python's compiled modules.
const BUILD_FOLDERS: [&str; 2] = ["node_modules", "__pycache__"];

/// The files in a worktree's Git directory that mark an operation in progress, with the
/// operation's name. `git am` uses `rebase-apply` too.
const OPERATIONS: [(&str, &str); 7] = [
    ("rebase-merge", "a rebase"),
    ("rebase-apply", "a rebase"),
    ("MERGE_HEAD", "a merge"),
    ("CHERRY_PICK_HEAD", "a cherry-pick"),
    ("REVERT_HEAD", "a revert"),
    ("sequencer/todo", "a cherry-pick or revert"),
    ("BISECT_START", "a bisect"),
];

/// Removes the linked worktrees of the current clone whose pull request merged.
///
/// # Errors
///
/// Returns the usage when the arguments are wrong. Returns an error when Git or GitHub CLI fails
/// in a way that stops the cleanup, not when a worktree is kept.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let dry_run = parse(args).ok_or(USAGE)?;
    let root = git(Path::new("."), &["rev-parse", "--show-toplevel"])?;
    clean(
        Path::new(root.trim()),
        dry_run,
        Lines::All,
        &gh::run,
        &mut io::stdout(),
    )
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Option<bool> {
    if args.next()? != "clean" {
        return None;
    }
    let dry_run = match args.next() {
        None => false,
        Some(arg) if arg == "--dry-run" => true,
        Some(_) => return None,
    };
    args.next().is_none().then_some(dry_run)
}

/// Cleans up the worktrees of the clone whose checkout is `root` once now, printing every line, and
/// again every ten minutes until the returned value is dropped, printing only what it removes or
/// fails to remove. It prints each failure and goes on.
pub(crate) fn keep_clean(root: &Path) -> Cleaner {
    report(clean(root, false, Lines::All, &gh::run, &mut io::stdout()));
    let root = root.to_owned();
    every(INTERVAL, move || {
        report(clean(
            &root,
            false,
            Lines::Removals,
            &gh::run,
            &mut io::stdout(),
        ));
    })
}

/// Runs `work` on a thread every `interval` until the returned value is dropped.
fn every(interval: Duration, mut work: impl FnMut() + Send + 'static) -> Cleaner {
    let (stop, stopped) = mpsc::channel::<()>();
    let thread = thread::spawn(move || {
        while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(interval) {
            work();
        }
    });
    Cleaner {
        stop: Some(stop),
        thread: Some(thread),
    }
}

/// The thread that cleans up while the watcher runs. Dropping it stops the thread after the
/// cleanup it's running, if any.
#[derive(Debug)]
pub(crate) struct Cleaner {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Cleaner {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn report(result: Result<(), Box<dyn Error>>) {
    if let Err(error) = result {
        let _ = writeln!(io::stderr(), "Could not clean up merged worktrees: {error}");
    }
}

/// A linked worktree on a branch, as `git worktree list --porcelain` gives it.
#[derive(Debug, PartialEq)]
struct Worktree {
    path: PathBuf,
    head: String,
    branch: String,
}

/// A merged pull request, as `gh pr list --json` gives it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    number: u64,
    head_ref_oid: String,
    merged_at: String,
    head_repository_owner: Option<Owner>,
    head_repository: Option<Repository>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    name_with_owner: String,
}

/// The owner of a pull request's head repository.
#[derive(Debug, Deserialize)]
struct Owner {
    login: String,
}

/// An open pull request, as `gh pr list --json number` gives it.
#[derive(Debug, Deserialize)]
struct Open {
    number: u64,
}

/// Whether the worktree's HEAD is the pull request's last head or an ancestor of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Containment {
    Contained,
    Outside,
    /// The pull request's last head isn't in the clone, and GitHub didn't give it.
    Missing,
    /// The pull request's last head isn't in the clone, and a dry run doesn't fetch it.
    Unfetched,
}

/// What the task found about a worktree whose branch has a merged pull request.
#[derive(Debug)]
struct Facts {
    /// Whether `git status` lists a change or an untracked file.
    changed: bool,
    /// Whether index flags can hide changes to tracked files from `git status`.
    hidden_changes: bool,
    /// The first ignored path that isn't build output, if any.
    ignored: Option<String>,
    /// The operation in progress, if any.
    operation: Option<&'static str>,
    containment: Containment,
    /// An open pull request that targets the branch, if any.
    open: Option<u64>,
}

#[derive(Debug, PartialEq)]
enum Decision {
    Remove,
    Keep(String),
}

/// Decides whether to remove a worktree from what the task found. `last_head` is the pull
/// request's last head.
fn decide(facts: &Facts, last_head: &str) -> Decision {
    let keep = |reason: &str| Decision::Keep(reason.to_owned());
    if facts.changed {
        return keep("it has uncommitted changes or untracked files");
    }
    if facts.hidden_changes {
        return keep("its index can hide changes to tracked files");
    }
    if let Some(path) = &facts.ignored {
        return keep(&format!(
            "it has ignored files that aren't build output: {path}"
        ));
    }
    if let Some(operation) = facts.operation {
        return keep(&format!("{operation} is in progress"));
    }
    match facts.containment {
        Containment::Outside => {
            return keep("its HEAD has commits that aren't in the pull request");
        }
        Containment::Missing => {
            let short = last_head.get(..12).unwrap_or(last_head);
            return keep(&format!(
                "the pull request's last head {short} isn't in this clone, and GitHub didn't \
                 give it"
            ));
        }
        Containment::Unfetched => {
            let short = last_head.get(..12).unwrap_or(last_head);
            return keep(&format!(
                "the pull request's last head {short} isn't in this clone, and a dry run doesn't \
                 fetch it"
            ));
        }
        Containment::Contained => {}
    }
    match facts.open {
        Some(number) => keep(&format!(
            "pull request #{number} is open against its branch"
        )),
        None => Decision::Remove,
    }
}

/// The linked worktrees on a branch other than `main`, from the output of
/// `git worktree list --porcelain`. The first entry is the main worktree, which it leaves out, as
/// it leaves out a bare, detached, locked, or prunable entry.
fn linked(porcelain: &str) -> Vec<Worktree> {
    porcelain
        .split("\n\n")
        .skip(1)
        .filter_map(|entry| {
            let mut path = None;
            let mut head = None;
            let mut branch = None;
            for line in entry.lines() {
                let (key, value) = line.split_once(' ').unwrap_or((line, ""));
                match key {
                    "worktree" => path = Some(PathBuf::from(value)),
                    "HEAD" => head = Some(value.to_owned()),
                    "branch" => branch = value.strip_prefix("refs/heads/").map(str::to_owned),
                    "bare" | "detached" | "locked" | "prunable" => return None,
                    _ => {}
                }
            }
            Some(Worktree {
                path: path?,
                head: head?,
                branch: branch.filter(|branch| branch != MAIN)?,
            })
        })
        .collect()
}

/// Runs GitHub CLI with the arguments and returns its output.
type Ask<'a> = &'a dyn Fn(&[&str]) -> Result<Vec<u8>, String>;

/// Which lines a cleanup prints.
#[derive(Clone, Copy, PartialEq)]
enum Lines {
    /// A line for each worktree with a merged pull request.
    All,
    /// Only the lines about a worktree it removes, or fails to remove.
    Removals,
}

/// Removes the linked worktrees of the clone whose checkout is `root`, other than `root` itself,
/// whose pull request merged, asking GitHub with `ask`, and writes a line to `out` for each one it
/// removes or keeps, as `lines` says. With `dry_run`, it writes what it would remove and removes
/// nothing.
fn clean(
    root: &Path,
    dry_run: bool,
    lines: Lines,
    ask: Ask<'_>,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let porcelain = git(root, &["worktree", "list", "--porcelain"])?;
    let current = fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    for worktree in linked(&porcelain) {
        if fs::canonicalize(&worktree.path).is_ok_and(|path| path == current) {
            continue;
        }
        let Some(repository) = push_repository(&worktree.path, &worktree.branch)? else {
            if lines == Lines::All {
                writeln!(
                    out,
                    "Kept {} ({}): cannot identify a single push repository.",
                    worktree.path.display(),
                    worktree.branch
                )?;
            }
            continue;
        };
        let Some(pull) = merged(ask, &worktree.branch, &repository)? else {
            continue;
        };
        let label = format!(
            "{} ({}, #{} merged)",
            worktree.path.display(),
            worktree.branch,
            pull.number
        );
        match decide(
            &facts(ask, root, &worktree, &pull, dry_run)?,
            &pull.head_ref_oid,
        ) {
            Decision::Keep(reason) => {
                if lines == Lines::All {
                    writeln!(out, "Kept {label}: {reason}.")?;
                }
            }
            Decision::Remove if dry_run => writeln!(out, "Would remove {label}.")?,
            Decision::Remove => match remove(root, &worktree) {
                Ok(()) => match delete_branch(root, &worktree) {
                    Ok(()) => writeln!(out, "Removed {label}.")?,
                    Err(error) => writeln!(out, "Removed {label}, but {error}.")?,
                },
                Err(message) => writeln!(out, "Kept {label}: {message}")?,
            },
        }
    }
    Ok(())
}

/// The GitHub repository that `branch` is pushed to: the repository of the branch's push remote,
/// the default push remote, the remote it tracks, the only remote, or `origin`, in that order.
/// Without one on GitHub, it's `Azure/double`. An unresolved remote or several destinations
/// cannot identify a single repository.
fn push_repository(worktree: &Path, branch: &str) -> Result<Option<String>, Box<dyn Error>> {
    for key in [
        format!("branch.{branch}.pushRemote"),
        "remote.pushDefault".to_owned(),
        format!("branch.{branch}.remote"),
    ] {
        let output = command(worktree).args(["config", "--get", &key]).output()?;
        if output.status.code() == Some(1) {
            continue;
        }
        let remote = succeeded(output, &format!("git config --get {key}"))?;
        return remote_repository(worktree, remote.trim());
    }
    let remotes = git(worktree, &["remote"])?;
    let mut names = remotes.lines();
    match (names.next(), names.next()) {
        (Some(only), None) => remote_repository(worktree, only),
        (Some(first), Some(second))
            if first == "origin" || second == "origin" || names.any(|name| name == "origin") =>
        {
            remote_repository(worktree, "origin")
        }
        _ => Ok(Some(REPOSITORY.to_owned())),
    }
}

fn remote_repository(worktree: &Path, remote: &str) -> Result<Option<String>, Box<dyn Error>> {
    if remote == "." {
        return Ok(Some(REPOSITORY.to_owned()));
    }
    let output = command(worktree)
        .args(["remote", "get-url", "--push", "--all", "--", remote])
        .output()?;
    if output.status.code() == Some(2) {
        return Ok(None);
    }
    let urls = succeeded(output, "git remote get-url --push --all")?;
    let mut urls = urls.lines();
    let Some(url) = urls.next() else {
        return Ok(None);
    };
    if urls.any(|other| other != url) {
        return Ok(None);
    }
    Ok(Some(
        github_repository(url).unwrap_or(REPOSITORY).to_owned(),
    ))
}

/// The pull request into `Azure/double` from `branch` in `repository` that merged
/// last, if any.
fn merged(ask: Ask<'_>, branch: &str, repository: &str) -> Result<Option<Pull>, Box<dyn Error>> {
    let (owner, _) = repository
        .split_once('/')
        .ok_or("Expected owner/repository.")?;
    let pulls: Vec<Pull> = gh::parse(&ask(&[
        "pr",
        "list",
        "--repo",
        REPOSITORY,
        "--head",
        branch,
        "--state",
        "merged",
        "--json",
        "number,headRefOid,mergedAt,headRepository,headRepositoryOwner",
    ])?)?;
    Ok(pulls
        .into_iter()
        .filter(|pull| {
            pull.head_repository_owner
                .as_ref()
                .is_some_and(|head| head.login.eq_ignore_ascii_case(owner))
                && pull
                    .head_repository
                    .as_ref()
                    .is_some_and(|head| head.name_with_owner.eq_ignore_ascii_case(repository))
        })
        .max_by(|a, b| a.merged_at.cmp(&b.merged_at)))
}

fn facts(
    ask: Ask<'_>,
    root: &Path,
    worktree: &Worktree,
    pull: &Pull,
    dry_run: bool,
) -> Result<Facts, Box<dyn Error>> {
    let hidden_changes = index_hides_changes(&worktree.path)?;
    let (changed, ignored) = status(&worktree.path)?;
    let operation = operation_in_progress(&worktree.path)?;
    let open: Vec<Open> = gh::parse(&ask(&[
        "pr",
        "list",
        "--repo",
        REPOSITORY,
        "--base",
        &worktree.branch,
        "--state",
        "open",
        "--json",
        "number",
    ])?)?;
    Ok(Facts {
        changed,
        hidden_changes,
        ignored,
        operation,
        containment: containment(root, &worktree.head, pull, !dry_run)?,
        open: open.first().map(|pull| pull.number),
    })
}

fn operation_in_progress(worktree: &Path) -> Result<Option<&'static str>, Box<dyn Error>> {
    let mut args = vec!["rev-parse"];
    for (file, _) in OPERATIONS {
        args.extend(["--git-path", file]);
    }
    let paths = git(worktree, &args)?;
    for (path, (_, operation)) in paths.lines().zip(OPERATIONS) {
        if worktree.join(path).try_exists()? {
            return Ok(Some(operation));
        }
    }
    Ok(None)
}

/// Whether the worktree has a change or an untracked file, and its first ignored path that isn't
/// build output, if any.
fn status(worktree: &Path) -> Result<(bool, Option<String>), Box<dyn Error>> {
    let status = git(
        worktree,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain",
            "-z",
            "--ignored=matching",
            "--untracked-files=normal",
        ],
    )?;
    Ok(sort(&status))
}

fn index_hides_changes(worktree: &Path) -> Result<bool, Box<dyn Error>> {
    let files = git(worktree, &["-c", "core.quotePath=true", "ls-files", "-v"])?;
    Ok(files.lines().any(|line| {
        // `S` marks skip-worktree, and a lowercase tag marks assume-unchanged.
        line.as_bytes()
            .first()
            .is_some_and(|tag| *tag == b'S' || tag.is_ascii_lowercase())
    }))
}

/// Sorts the output of `git status --porcelain -z --ignored=matching` into whether it lists a
/// change or an untracked file, and the first ignored path that isn't build output.
fn sort(status: &str) -> (bool, Option<String>) {
    let mut changed = false;
    let mut ignored = None;
    for entry in status.split('\0').filter(|entry| !entry.is_empty()) {
        match entry.strip_prefix("!! ") {
            Some(path) if is_build_output(path) => {}
            Some(path) => {
                ignored.get_or_insert_with(|| path.to_owned());
            }
            None => changed = true,
        }
    }
    (changed, ignored)
}

/// Whether the ignored `path`, relative to the worktree, is output that a build makes again.
fn is_build_output(path: &str) -> bool {
    if BUILD_OUTPUT.contains(&path) {
        return true;
    }
    let folders = path
        .strip_suffix('/')
        .unwrap_or_else(|| path.rsplit_once('/').map_or("", |(folders, _)| folders));
    folders.split('/').any(|folder| {
        BUILD_FOLDERS
            .iter()
            .any(|build| folder.eq_ignore_ascii_case(build))
    })
}

/// Whether `head` is the pull request's last head or an ancestor of it. When the clone lacks the
/// last head and `fetch` is set, it fetches `refs/pull/<number>/head` from
/// `https://github.com/Azure/double.git`.
fn containment(
    root: &Path,
    head: &str,
    pull: &Pull,
    fetch: bool,
) -> Result<Containment, Box<dyn Error>> {
    let last = &pull.head_ref_oid;
    if !has_commit(root, last)? {
        if !fetch {
            return Ok(Containment::Unfetched);
        }
        if !(fetched(root, pull.number)? && has_commit(root, last)?) {
            return Ok(Containment::Missing);
        }
    }
    let status = command(root)
        .args(["merge-base", "--is-ancestor", head, last])
        .status()?;
    match status.code() {
        Some(0) => Ok(Containment::Contained),
        Some(1) => Ok(Containment::Outside),
        _ => Err(format!("git merge-base --is-ancestor failed with {status}.").into()),
    }
}

fn has_commit(root: &Path, commit: &str) -> Result<bool, Box<dyn Error>> {
    let output = command(root)
        .args(["cat-file", "-e", &format!("{commit}^{{commit}}")])
        .output()?;
    Ok(output.status.success())
}

/// Fetches the pull request's last head from `Azure/double` over HTTPS, which needs no
/// credentials, and returns whether that succeeded.
fn fetched(root: &Path, number: u64) -> Result<bool, Box<dyn Error>> {
    let output = command(root)
        .args(["fetch", "--quiet", "--no-tags"])
        .arg(format!("https://github.com/{REPOSITORY}.git"))
        .arg(format!("refs/pull/{number}/head"))
        .output()?;
    Ok(output.status.success())
}

/// The owner and name of the repository that `url` addresses on GitHub.
fn github_repository(url: &str) -> Option<&str> {
    let (host, path) = match url.split_once("://") {
        Some(("http" | "https" | "ssh" | "git", address)) => address.split_once('/')?,
        Some(_) => return None,
        None => url.split_once(':')?,
    };
    if host.contains('/') || !host.rsplit('@').next()?.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then_some(path)
}

/// Checks again that the worktree is as the task found it, then removes it.
fn remove(root: &Path, worktree: &Worktree) -> Result<(), String> {
    let unchanged = index_hides_changes(&worktree.path).is_ok_and(|hidden| !hidden)
        && status(&worktree.path).is_ok_and(|(changed, ignored)| !changed && ignored.is_none())
        && operation_in_progress(&worktree.path).is_ok_and(|operation| operation.is_none());
    let unchanged = unchanged
        && git(root, &["worktree", "list", "--porcelain"])
            .is_ok_and(|entries| linked(&entries).contains(worktree));
    if !unchanged {
        return Err("it changed while the task checked it.".to_owned());
    }
    let output = command(root)
        .arg("worktree")
        .arg("remove")
        .arg(&worktree.path)
        .output()
        .map_err(|error| format!("git worktree remove didn't start: {error}."))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        let message = message.lines().collect::<Vec<_>>().join(" ");
        return Err(format!("git worktree remove failed: {}", message.trim()));
    }
    Ok(())
}

/// Deletes the branch only if no other worktree uses it and it still points at the checked HEAD.
fn delete_branch(root: &Path, worktree: &Worktree) -> Result<(), Box<dyn Error>> {
    let branch = format!("refs/heads/{}", worktree.branch);
    let entries = git(root, &["worktree", "list", "--porcelain", "-z"])?;
    let checkout = format!("branch {branch}");
    if entries.split('\0').any(|field| field == checkout) {
        return Err("its branch is checked out in another worktree".into());
    }
    if branch_in_progress(root, &branch, &worktree.branch)? {
        return Err("its branch is in use in another worktree".into());
    }
    git(root, &["update-ref", "-d", &branch, &worktree.head]).map(drop)
}

fn branch_in_progress(root: &Path, branch: &str, short: &str) -> Result<bool, Box<dyn Error>> {
    let common = git(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let common = Path::new(common.trim_end_matches(['\r', '\n']));
    if operation_uses_branch(common, branch, short)? {
        return Ok(true);
    }
    let entries = match fs::read_dir(common.join("worktrees")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        if operation_uses_branch(&entry?.path(), branch, short)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A rebase or bisect can use a branch while the worktree's HEAD is detached.
fn operation_uses_branch(git_dir: &Path, branch: &str, short: &str) -> io::Result<bool> {
    for (file, alternate) in [
        ("rebase-merge/head-name", branch),
        ("rebase-apply/head-name", branch),
        ("rebase-merge/update-refs", branch),
        ("BISECT_START", short),
    ] {
        match fs::read_to_string(git_dir.join(file)) {
            Ok(contents)
                if contents
                    .lines()
                    .any(|line| line == branch || line == alternate) =>
            {
                return Ok(true);
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

/// Git in `dir`, which never waits for a person: it reads nothing from the terminal and asks for
/// no credentials.
fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never");
    command
}

fn git(dir: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = command(dir).args(args).output()?;
    succeeded(output, &format!("git {}", args.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "\
worktree /src/double
HEAD 1111111111111111111111111111111111111111
branch refs/heads/feature

worktree /src/feature
HEAD 2222222222222222222222222222222222222222
branch refs/heads/dev/feature

worktree /src/detached
HEAD 3333333333333333333333333333333333333333
detached

worktree /src/locked
HEAD 4444444444444444444444444444444444444444
branch refs/heads/dev/locked
locked in use

worktree /src/gone
HEAD 5555555555555555555555555555555555555555
branch refs/heads/dev/gone
prunable gitdir file points to non-existent location

worktree /src/main
HEAD 6666666666666666666666666666666666666666
branch refs/heads/main
";

    #[test]
    fn only_linked_worktrees_on_a_branch_other_than_main_are_considered() {
        assert_eq!(
            linked(LIST),
            vec![Worktree {
                path: PathBuf::from("/src/feature"),
                head: "2".repeat(40),
                branch: "dev/feature".to_owned(),
            }]
        );
    }

    fn facts() -> Facts {
        Facts {
            changed: false,
            hidden_changes: false,
            ignored: None,
            operation: None,
            containment: Containment::Contained,
            open: None,
        }
    }

    #[test]
    fn a_worktree_is_removed_only_when_nothing_in_it_would_be_lost() {
        let last = "0123456789abcdef";
        assert_eq!(decide(&facts(), last), Decision::Remove);
        let kept = [
            (
                Facts {
                    changed: true,
                    ..facts()
                },
                "it has uncommitted changes or untracked files",
            ),
            (
                Facts {
                    ignored: Some("local.env".to_owned()),
                    ..facts()
                },
                "it has ignored files that aren't build output: local.env",
            ),
            (
                Facts {
                    operation: Some("a merge"),
                    ..facts()
                },
                "a merge is in progress",
            ),
            (
                Facts {
                    containment: Containment::Outside,
                    ..facts()
                },
                "its HEAD has commits that aren't in the pull request",
            ),
            (
                Facts {
                    containment: Containment::Missing,
                    ..facts()
                },
                "the pull request's last head 0123456789ab isn't in this clone, and GitHub \
                 didn't give it",
            ),
            (
                Facts {
                    containment: Containment::Unfetched,
                    ..facts()
                },
                "the pull request's last head 0123456789ab isn't in this clone, and a dry run \
                 doesn't fetch it",
            ),
            (
                Facts {
                    open: Some(9),
                    ..facts()
                },
                "pull request #9 is open against its branch",
            ),
        ];
        for (facts, reason) in kept {
            assert_eq!(decide(&facts, last), Decision::Keep(reason.to_owned()));
        }
    }

    #[test]
    fn only_build_output_may_be_ignored() {
        assert_eq!(sort(""), (false, None));
        assert_eq!(
            sort("!! target/\0!! portal/node_modules/\0!! tools/__pycache__/x.pyc\0"),
            (false, None)
        );
        assert_eq!(sort("!! .devcontainer/build-args\0"), (false, None));
        for kept in ["tests/dns/bin/Debug/", "src/obj/x.o", "tools/bin/x"] {
            assert_eq!(
                sort(&format!("!! {kept}\0")),
                (false, Some(kept.to_owned())),
                "{kept}"
            );
        }
        assert_eq!(
            sort("!! target/\0!! local.env\0!! .vscode/notes.md\0"),
            (false, Some("local.env".to_owned()))
        );
        assert_eq!(
            sort("!! crates/target/\0"),
            (false, Some("crates/target/".to_owned()))
        );
        assert_eq!(
            sort("!! binary.log\0"),
            (false, Some("binary.log".to_owned()))
        );
        assert_eq!(sort(" M file.txt\0!! target/\0"), (true, None));
        assert_eq!(sort("?? notes/\0"), (true, None));
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness chooses its scratch directory"
    )]
    fn a_background_cleanup_writes_only_what_it_removes() {
        let dir =
            std::env::temp_dir().join(format!("xtask-worktrees-lines-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let main = dir.join("main");
        fs::create_dir_all(&main).expect("the scratch clone is made");
        let git = |current: &Path, args: &[&str]| {
            let output = Command::new("git")
                .current_dir(current)
                .env("GIT_CONFIG_GLOBAL", dir.join("global"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
                .args(args)
                .output()
                .expect("git starts");
            assert!(output.status.success(), "git {args:?} failed");
            String::from_utf8(output.stdout).expect("git prints UTF-8")
        };
        git(&main, &["init", "--quiet", "--initial-branch", "trunk"]);
        git(
            &main,
            &["commit", "--quiet", "--allow-empty", "-m", "First"],
        );
        for branch in ["done", "dirty", "lost"] {
            git(
                &main,
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    branch,
                    &format!("../{branch}"),
                ],
            );
        }
        fs::write(dir.join("dirty").join("notes.txt"), "notes\n").expect("the file is written");
        git(&main, &["config", "branch.lost.pushRemote", "missing"]);
        let head = git(&main, &["rev-parse", "HEAD"]).trim().to_owned();
        let ask = |args: &[&str]| -> Result<Vec<u8>, String> {
            Ok(if args.contains(&"merged") {
                format!(
                    r#"[{{"number":7,"headRefOid":"{head}","mergedAt":"2027-01-01T00:00:00Z","headRepository":{{"nameWithOwner":"Azure/double"}},"headRepositoryOwner":{{"login":"Azure"}}}}]"#
                )
            } else {
                "[]".to_owned()
            }
            .into_bytes())
        };
        let mut out = Vec::new();
        clean(&main, false, Lines::Removals, &ask, &mut out).expect("the cleanup runs");
        let printed = String::from_utf8(out).expect("the cleanup writes UTF-8");
        assert!(printed.starts_with("Removed "), "{printed}");
        assert!(printed.ends_with("done (done, #7 merged).\n"), "{printed}");
        assert!(!printed.contains("Kept"), "{printed}");
        assert!(!dir.join("done").exists());
        assert!(dir.join("dirty").exists());
        assert!(dir.join("lost").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropping_the_cleaner_doesnt_wait_for_the_interval() {
        let cleaner = every(Duration::from_hours(1), || {});
        let (done, dropped) = mpsc::channel();
        thread::spawn(move || {
            drop(cleaner);
            let _ = done.send(());
        });
        dropped
            .recv_timeout(Duration::from_secs(5))
            .expect("the drop returns before the interval");
    }

    #[test]
    fn the_work_repeats_until_the_cleaner_is_dropped() {
        let (done, runs) = mpsc::channel();
        let cleaner = every(Duration::from_millis(1), move || {
            let _ = done.send(());
        });
        for _ in 0..3 {
            runs.recv_timeout(Duration::from_secs(10))
                .expect("the work runs again");
        }
        drop(cleaner);
        while runs.try_recv().is_ok() {}
        assert_eq!(runs.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn the_repository_is_read_from_a_github_address() {
        for url in [
            "https://github.com/dev/double.git",
            "git@github.com:dev/double.git",
            "ssh://git@github.com/dev/double/",
        ] {
            assert_eq!(github_repository(url), Some("dev/double"), "{url}");
        }
        for url in [
            "/src/double",
            "https://example.com/dev/double.git",
            "https://github.com/dev",
            "https://evilgithub.com/dev/double.git",
            "https://example.com/github.com/dev/double.git",
        ] {
            assert_eq!(github_repository(url), None, "{url}");
        }
    }

    #[test]
    fn the_arguments_are_clean_and_an_optional_dry_run() {
        let parsed = |args: &[&str]| parse(args.iter().map(OsString::from));
        assert_eq!(parsed(&["clean"]), Some(false));
        assert_eq!(parsed(&["clean", "--dry-run"]), Some(true));
        for wrong in [
            &[][..],
            &["--dry-run"],
            &["clean", "--force"],
            &["clean", "--dry-run", "--dry-run"],
        ] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
    }
}
