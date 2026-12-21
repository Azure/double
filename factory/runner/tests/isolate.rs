//! `runner isolate` gives a run a repository in which no other run's commit can be found.
#![cfg(test)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// A scratch folder under the system temporary directory, removed when it drops.
struct Scratch(PathBuf);

impl Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(test: &str) -> Self {
        let root = env::temp_dir().join(format!("factory-isolate-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git_in(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(["-c", "user.name=Run", "-c", "user.email=run@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_in(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Commits `file` with `text` in `dir` and returns the commit's full ID.
fn commit(dir: &Path, file: &str, text: &str) -> String {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "--quiet", "--message", text]);
    git(dir, &["rev-parse", "HEAD"])
}

fn isolate(source: &Path, base: &str, branch: &str, dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_runner"))
        .arg("isolate")
        .args(["--source", &source.display().to_string(), "--base", base])
        .args(["--branch", branch, "--dir", &dir.display().to_string()])
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Asserts that no command in `dir` finds `commit`, by name or by ID.
fn cannot_reach(dir: &Path, branch: &str, commit: &str) {
    for args in [
        vec!["log", "--oneline", branch],
        vec!["log", "--oneline", commit],
        vec!["show", "--stat", commit],
        vec!["show", "--stat", branch],
        vec!["cat-file", "-e", commit],
        vec!["cherry-pick", commit],
        vec!["cherry-pick", branch],
        vec!["fetch", "origin", branch],
    ] {
        let out = git_in(dir, &args);
        assert!(!out.status.success(), "git {args:?} reached {commit}");
    }
    assert_eq!(
        git(dir, &["branch", "--all", "--format=%(refname)"])
            .lines()
            .count(),
        1
    );
    assert_eq!(git(dir, &["remote"]), "");
}

/// A run's repository holds its target base and its own branch. A branch another run parked in
/// the source repository, which a worktree of that repository reads, is neither listed nor
/// found by name or by ID, and a commit made on the source's branch after the base isn't there.
#[test]
fn another_runs_commits_cannot_be_reached() {
    let scratch = Scratch::new("reach");
    let source = scratch.path("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    let base = commit(&source, "service.txt", "base");

    // The first run builds on its own branch, and its result is parked in the source.
    let first = scratch.path("first");
    let made = isolate(&source, &base, "factory/first", &first);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    assert!(
        !first.join(".git").join("FETCH_HEAD").exists(),
        "the fetch left a record of the source"
    );
    let parked = commit(&first, "first.txt", "first run's work");
    git(
        &source,
        &[
            "fetch",
            "--quiet",
            &first.display().to_string(),
            "factory/first:factory/first",
        ],
    );
    assert_eq!(git(&source, &["rev-parse", "factory/first"]), parked);

    // The target base is an earlier commit than the source's branch tip.
    let later = commit(&source, "later.txt", "main moves on");

    // A worktree of the source reads the parked work, which is the exposure.
    let shared = scratch.path("shared");
    git(
        &source,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            &shared.display().to_string(),
            &base,
        ],
    );
    git(&shared, &["show", "--stat", "factory/first"]);

    let second = scratch.path("second");
    let made = isolate(&source, &base, "factory/second", &second);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );

    assert_eq!(git(&second, &["rev-parse", "HEAD"]), base);
    assert_eq!(
        git(&second, &["branch", "--show-current"]),
        "factory/second"
    );
    assert_eq!(
        fs::read_to_string(second.join("service.txt")).unwrap(),
        "base"
    );
    assert_eq!(git(&second, &["log", "--format=%H"]), base);
    cannot_reach(&second, "factory/first", &parked);
    cannot_reach(&second, "main", &later);

    // The run keeps working on its own branch, and the source can take the result.
    let own = commit(&second, "second.txt", "second run's work");
    git(
        &source,
        &[
            "fetch",
            "--quiet",
            &second.display().to_string(),
            "factory/second:factory/second",
        ],
    );
    assert_eq!(git(&source, &["rev-parse", "factory/second"]), own);
}

/// A base that isn't a commit of the source, a branch name Git refuses, and a folder that
/// exists fail before anything is created or changed.
#[test]
fn bad_arguments_leave_nothing_behind() {
    let scratch = Scratch::new("bad");
    let source = scratch.path("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    let base = commit(&source, "service.txt", "base");

    let dir = scratch.path("run");
    for (base, branch) in [("0".repeat(40), "factory/run"), (base.clone(), "bad..name")] {
        let out = isolate(&source, &base, branch, &dir);
        assert!(!out.status.success());
        assert!(!dir.exists(), "{branch} left {} behind", dir.display());
    }
    fs::create_dir_all(&dir).unwrap();
    assert!(
        !isolate(&source, &base, "factory/run", &dir)
            .status
            .success()
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

/// A directory inside a Git repository is refused, because an agent could reach that repository
/// with `git -C ..`, and a bare source that Git declines to open fails with Git's own reason.
#[test]
fn unsafe_places_are_refused_with_the_reason() {
    let scratch = Scratch::new("places");
    let source = scratch.path("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    let base = commit(&source, "service.txt", "base");

    let inside = source.join("runs").join("one");
    let out = isolate(&source, &base, "factory/one", &inside);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("inside a Git repository"));
    assert!(!inside.exists());

    let mirror = scratch.path("mirror.git");
    git(
        &scratch.path(""),
        &[
            "clone",
            "--quiet",
            "--bare",
            &source.display().to_string(),
            &mirror.display().to_string(),
        ],
    );
    let out = Command::new(env!("CARGO_BIN_EXE_runner"))
        .arg("isolate")
        .args(["--source", &mirror.display().to_string(), "--base", "main"])
        .args([
            "--branch",
            "factory/two",
            "--dir",
            &scratch.path("two").display().to_string(),
        ])
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "safe.bareRepository")
        .env("GIT_CONFIG_VALUE_0", "explicit")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(stderr.contains("bare repository"), "{stderr}");
    assert!(!scratch.path("two").exists());
}

/// Callers that race for one directory get one winner; each loser fails and leaves the
/// winner's repository, with its commit, intact.
#[test]
fn racing_callers_leave_the_winner_intact() {
    let scratch = Scratch::new("race");
    let source = scratch.path("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet", "--initial-branch=main"]);
    let base = commit(&source, "service.txt", "base");
    let dir = scratch.path("runs").join("one");

    let outcomes: Vec<Output> = (0..8)
        .map(|_| {
            let (source, base, dir) = (source.clone(), base.clone(), dir.clone());
            std::thread::spawn(move || isolate(&source, &base, "factory/one", &dir))
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|caller| caller.join().unwrap())
        .collect();

    let winners = outcomes.iter().filter(|out| out.status.success()).count();
    assert_eq!(winners, 1, "one caller wins the directory");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), base);
    assert_eq!(git(&dir, &["branch", "--show-current"]), "factory/one");
}
