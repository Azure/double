//! Tests for `cargo xtask worktrees clean`, which removes the linked worktrees whose pull request
//! merged.
//!
//! Each test runs the task with the real Git in its own small repository, whose main worktree is on
//! `trunk` and whose linked worktree `feature` is on the branch `feature`, and which ignores
//! `*.env`, `/target/`, and `bin/`. Git reads only a scratch global configuration there, and the
//! repository's own configuration can send the address of `Azure/double` to a local bare
//! repository. [A stand-in](support/gh_stand_in.rs) for GitHub CLI, first on `PATH`, gives the
//! answers each test writes, so no test calls GitHub.

use std::env::{self, consts::EXE_SUFFIX};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

/// The stand-in's answer to the task's question about the merged pull requests of `branch`.
fn merged_question(branch: &str) -> String {
    format!(
        "pr list --repo Azure/double --head {branch} --state merged --json number,headRefOid,mergedAt,headRepositoryOwner"
    )
}

/// A repository with a linked worktree, a stand-in GitHub CLI, and a scratch global
/// configuration, removed when dropped.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("worktrees-{name}-{}", process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("a stale scratch directory is removed");
        }
        for folder in ["programs", "main"] {
            fs::create_dir_all(dir.join(folder)).expect("the folder is created");
        }
        fs::write(dir.join("global"), "").expect("the configuration is written");
        let scratch = Self { dir };
        scratch.compile();
        let main = scratch.main();
        scratch.git(
            &main,
            &["init", "--quiet", "--template=", "--initial-branch=trunk"],
        );
        fs::write(main.join("file.txt"), "start\n").expect("the file is written");
        fs::write(main.join(".gitignore"), "*.env\n/target/\nbin/\n").expect("the file is written");
        scratch.commit(&main, "Start");
        scratch.git(
            &main,
            &["worktree", "add", "--quiet", "-b", "feature", "../feature"],
        );
        fs::write(scratch.feature().join("file.txt"), "change\n").expect("the file is written");
        scratch.commit(&scratch.feature(), "Change");
        scratch
    }

    fn compile(&self) {
        let built = Command::new("rustc")
            .args(["--edition", "2024", "-o"])
            .arg(self.dir.join("programs").join(format!("gh{EXE_SUFFIX}")))
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/gh_stand_in.rs"))
            .output()
            .expect("rustc starts");
        assert!(built.status.success(), "{}", text(&built));
    }

    fn main(&self) -> PathBuf {
        self.dir.join("main")
    }

    fn feature(&self) -> PathBuf {
        self.dir.join("feature")
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the task finds the real Git on the PATH the test harness gives it"
    )]
    fn command(&self, program: impl AsRef<OsStr>, current: &Path) -> Command {
        let path = env::var_os("PATH").unwrap_or_default();
        let folders = [self.dir.join("programs")].into_iter();
        let path = env::join_paths(folders.chain(env::split_paths(&path))).expect("PATH joins");
        let mut command = Command::new(program);
        command
            .current_dir(current)
            .env("PATH", path)
            .env("STAND_IN_DIR", &self.dir)
            .env("GIT_CONFIG_GLOBAL", self.dir.join("global"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE");
        command
    }

    fn git(&self, current: &Path, args: &[&str]) -> String {
        let output = self
            .command("git", current)
            .args(args)
            .output()
            .expect("git starts");
        assert!(output.status.success(), "git {args:?}:\n{}", text(&output));
        String::from_utf8(output.stdout).expect("Git prints UTF-8")
    }

    fn commit(&self, current: &Path, message: &str) {
        self.git(current, &["add", "--all"]);
        self.git(
            current,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--no-verify",
                &format!("--message={message}"),
            ],
        );
    }

    fn head(&self, current: &Path) -> String {
        self.git(current, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// Has the stand-in GitHub CLI give `answer` to `question`, after the answers it already has.
    fn answer(&self, question: &str, answer: &str) {
        let file = self.dir.join("gh-answers");
        let answers =
            fs::read_to_string(&file).unwrap_or_default() + question + "\t" + answer + "\n";
        fs::write(file, answers).expect("the answers are written");
    }

    /// Has the stand-in say that pull request 7, whose last head was `head`, merged `branch`.
    fn merged(&self, branch: &str, head: &str) {
        self.merged_from("Azure", branch, head);
    }

    /// Has the stand-in say that pull request 7 from the fork of `owner`, whose last head was
    /// `head`, merged `branch`.
    fn merged_from(&self, owner: &str, branch: &str, head: &str) {
        self.answer(
            &merged_question(branch),
            &format!(
                r#"[{{"number":7,"headRefOid":"{head}","mergedAt":"2027-01-01T08:00:00Z","headRepositoryOwner":{{"id":"1","login":"{owner}"}}}}]"#
            ),
        );
    }

    /// Makes a bare repository that `https://github.com/Azure/double.git` leads to in this clone,
    /// and pushes a commit on the feature there as `refs/pull/7/head` from another clone, so this
    /// clone lacks it. Returns that commit.
    fn pull_head_on_remote(&self) -> String {
        self.git(&self.dir, &["init", "--quiet", "--bare", "remote.git"]);
        let remote = self.dir.join("remote.git");
        let url = remote
            .to_str()
            .expect("the path is UTF-8")
            .replace('\\', "/");
        let main = self.main();
        let key = format!("url.{url}.insteadOf");
        self.git(
            &main,
            &["config", &key, "https://github.com/Azure/double.git"],
        );
        self.git(
            &main,
            &[
                "push",
                "--quiet",
                "https://github.com/Azure/double.git",
                "feature",
            ],
        );
        self.git(
            &self.dir,
            &[
                "clone",
                "--quiet",
                "--branch",
                "feature",
                "remote.git",
                "other",
            ],
        );
        let other = self.dir.join("other");
        fs::write(other.join("file.txt"), "pushed\n").expect("the file is written");
        self.commit(&other, "Pushed from elsewhere");
        self.git(
            &other,
            &["push", "--quiet", "origin", "HEAD:refs/pull/7/head"],
        );
        self.head(&other)
    }

    /// Has the stand-in say that the feature's pull request merged with the feature's HEAD.
    fn feature_merged(&self) {
        self.merged("feature", &self.head(&self.feature()));
    }

    fn clean(&self, current: &Path, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_xtask"), current)
            .args(["worktrees", "clean"])
            .args(args)
            .output()
            .expect("xtask starts")
    }

    /// Runs the task from the main worktree, checks that it succeeded, and returns what it printed.
    fn clean_from_main(&self, args: &[&str]) -> String {
        let output = self.clean(&self.main(), args);
        assert!(output.status.success(), "{}", text(&output));
        String::from_utf8(output.stdout).expect("the task prints UTF-8")
    }

    fn branches(&self) -> String {
        self.git(&self.main(), &["branch", "--format=%(refname:short)"])
    }

    /// Asserts that the task printed one line about the feature, which says it kept the feature
    /// and ends with `end`, and that the feature and its branch are still there.
    fn assert_kept(&self, printed: &str, end: &str) {
        let line = printed.strip_suffix('\n').expect("a line is printed");
        assert!(line.starts_with("Kept "), "{printed}");
        assert!(
            line.ends_with(&format!("feature (feature, #7 merged): {end}")),
            "{printed}"
        );
        assert!(self.feature().exists());
        assert_eq!(self.branches(), "feature\ntrunk\n");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn wrong_arguments_print_the_usage() {
    let scratch = Scratch::new("usage");
    for wrong in [&[][..], &["--force"], &["--dry-run", "--dry-run"]] {
        let output = scratch
            .command(env!("CARGO_BIN_EXE_xtask"), &scratch.main())
            .arg("worktrees")
            .args(if wrong.is_empty() {
                &[][..]
            } else {
                &["clean"]
            })
            .args(wrong)
            .output()
            .expect("xtask starts");
        assert_eq!(output.status.code(), Some(1), "{wrong:?}");
        assert!(
            text(&output).starts_with("Usage: cargo xtask worktrees clean"),
            "{}",
            text(&output)
        );
    }
}

#[test]
fn a_clean_worktree_whose_pull_request_merged_is_removed_with_its_branch() {
    let scratch = Scratch::new("removed");
    scratch.feature_merged();
    let printed = scratch.clean_from_main(&[]);
    let line = printed.strip_suffix('\n').expect("a line is printed");
    assert!(line.starts_with("Removed "), "{printed}");
    assert!(line.ends_with("feature (feature, #7 merged)."), "{printed}");
    assert!(!scratch.feature().exists());
    assert_eq!(scratch.branches(), "trunk\n");
    let listed = scratch.git(&scratch.main(), &["worktree", "list", "--porcelain"]);
    assert_eq!(listed.matches("worktree ").count(), 1, "{listed}");
}

#[test]
fn a_worktree_whose_head_is_older_than_the_pull_requests_last_head_is_removed() {
    let scratch = Scratch::new("older");
    let before = scratch.head(&scratch.feature());
    fs::write(scratch.feature().join("file.txt"), "pushed\n").expect("the file is written");
    scratch.commit(&scratch.feature(), "Pushed from elsewhere");
    let last = scratch.head(&scratch.feature());
    scratch.git(&scratch.feature(), &["reset", "--quiet", "--hard", &before]);
    scratch.merged("feature", &last);
    let printed = scratch.clean_from_main(&[]);
    assert!(printed.starts_with("Removed "), "{printed}");
    assert!(!scratch.feature().exists());
}

#[test]
fn a_worktree_with_an_uncommitted_change_is_kept() {
    let scratch = Scratch::new("changed");
    scratch.feature_merged();
    fs::write(scratch.feature().join("file.txt"), "edited\n").expect("the file is written");
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(&printed, "it has uncommitted changes or untracked files.");
}

#[test]
fn a_worktree_with_an_untracked_file_is_kept() {
    let scratch = Scratch::new("untracked");
    scratch.feature_merged();
    fs::create_dir_all(scratch.feature().join("notes")).expect("the folder is created");
    fs::write(scratch.feature().join("notes/draft.txt"), "draft\n").expect("the file is written");
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(&printed, "it has uncommitted changes or untracked files.");
}

#[test]
fn a_worktree_with_a_commit_that_isnt_in_the_pull_request_is_kept() {
    let scratch = Scratch::new("ahead");
    scratch.feature_merged();
    fs::write(scratch.feature().join("file.txt"), "more\n").expect("the file is written");
    scratch.commit(&scratch.feature(), "More");
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(
        &printed,
        "its HEAD has commits that aren't in the pull request.",
    );
}

#[test]
fn a_worktree_whose_pull_request_head_cant_be_fetched_is_kept() {
    let scratch = Scratch::new("missing");
    let nowhere = scratch.dir.join("nowhere.git");
    let key = format!(
        "url.{}.insteadOf",
        nowhere
            .to_str()
            .expect("the path is UTF-8")
            .replace('\\', "/")
    );
    scratch.git(
        &scratch.main(),
        &["config", &key, "https://github.com/Azure/double.git"],
    );
    scratch.merged("feature", "0123456789abcdef0123456789abcdef01234567");
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(
        &printed,
        "the pull request's last head 0123456789ab isn't in this clone, and GitHub didn't give \
         it.",
    );
}

#[test]
fn a_worktree_with_a_rebase_in_progress_is_kept() {
    let scratch = Scratch::new("rebase");
    scratch.feature_merged();
    let marker = scratch.git(
        &scratch.feature(),
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "rebase-merge",
        ],
    );
    fs::create_dir_all(marker.trim()).expect("the rebase marker is created");
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(&printed, "a rebase is in progress.");
}

#[test]
fn a_worktree_whose_branch_is_the_base_of_an_open_pull_request_is_kept() {
    let scratch = Scratch::new("open");
    scratch.feature_merged();
    scratch.answer(
        "pr list --repo Azure/double --base feature --state open --json number",
        r#"[{"number":9}]"#,
    );
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(&printed, "pull request #9 is open against its branch.");
}

#[test]
fn a_worktree_without_a_merged_pull_request_is_left_alone_silently() {
    let scratch = Scratch::new("unmerged");
    assert_eq!(scratch.clean_from_main(&[]), "");
    assert!(scratch.feature().exists());
    assert_eq!(scratch.branches(), "feature\ntrunk\n");
}

#[test]
fn a_dry_run_removes_nothing() {
    let scratch = Scratch::new("dry-run");
    scratch.feature_merged();
    let printed = scratch.clean_from_main(&["--dry-run"]);
    let line = printed.strip_suffix('\n').expect("a line is printed");
    assert!(line.starts_with("Would remove "), "{printed}");
    assert!(line.ends_with("feature (feature, #7 merged)."), "{printed}");
    assert!(scratch.feature().exists());
    assert_eq!(scratch.branches(), "feature\ntrunk\n");
}

/// Run from the linked worktree, the task considers neither the main worktree nor the checkout
/// it runs in, although GitHub says both branches merged.
#[test]
fn the_main_worktree_and_the_current_checkout_are_never_considered() {
    let scratch = Scratch::new("main");
    scratch.merged("trunk", &scratch.head(&scratch.main()));
    scratch.feature_merged();
    let output = scratch.clean(&scratch.feature(), &[]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(scratch.main().exists());
    assert!(scratch.feature().exists());
    assert_eq!(scratch.branches(), "feature\ntrunk\n");
}

#[test]
fn a_github_cli_failure_fails_the_task() {
    let scratch = Scratch::new("gh-fails");
    let output = scratch
        .command(env!("CARGO_BIN_EXE_xtask"), &scratch.main())
        .args(["worktrees", "clean"])
        .env("STAND_IN_GH_EXIT", "4")
        .output()
        .expect("xtask starts");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("GitHub CLI failed with exit code 4."),
        "{}",
        text(&output)
    );
    assert!(scratch.feature().exists());
}

#[test]
fn a_worktree_with_an_ignored_file_that_isnt_build_output_is_kept() {
    let scratch = Scratch::new("ignored");
    scratch.feature_merged();
    fs::write(scratch.feature().join("local.env"), "SECRET=1\n").expect("the file is written");
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(
        &printed,
        "it has ignored files that aren't build output: local.env.",
    );
    assert!(scratch.feature().join("local.env").exists());
}

#[test]
fn a_worktree_whose_only_ignored_files_are_build_output_is_removed() {
    let scratch = Scratch::new("build-output");
    scratch.feature_merged();
    fs::create_dir_all(scratch.feature().join("target/debug")).expect("the folder is created");
    fs::write(scratch.feature().join("target/debug/program"), "built\n")
        .expect("the file is written");
    let printed = scratch.clean_from_main(&[]);
    assert!(printed.starts_with("Removed "), "{printed}");
    assert!(!scratch.feature().exists());
}

/// The stand-in commits in the feature when the task asks about open pull requests, which it does
/// after it read the feature's HEAD.
#[test]
fn a_worktree_whose_branch_moves_while_the_task_checks_it_is_kept() {
    let scratch = Scratch::new("moved");
    scratch.feature_merged();
    let output = scratch
        .command(env!("CARGO_BIN_EXE_xtask"), &scratch.main())
        .args(["worktrees", "clean"])
        .env("STAND_IN_GH_COMMIT", scratch.feature())
        .output()
        .expect("xtask starts");
    assert!(output.status.success(), "{}", text(&output));
    scratch.assert_kept(
        &String::from_utf8_lossy(&output.stdout),
        "it changed while the task checked it.",
    );
    assert_eq!(
        scratch.git(&scratch.feature(), &["log", "-1", "--format=%s"]),
        "Later\n"
    );
}

impl Scratch {
    /// Adds the remote `name` for the fork of `owner`.
    fn add_fork(&self, name: &str, owner: &str) {
        let url = format!("https://github.com/{owner}/double.git");
        self.git(&self.main(), &["remote", "add", name, &url]);
    }

    /// Has the feature track the branch of the same name in the fork of `owner`.
    fn track_fork(&self, owner: &str) {
        let main = self.main();
        self.add_fork("fork", owner);
        self.git(&main, &["config", "branch.feature.remote", "fork"]);
        self.git(
            &main,
            &["config", "branch.feature.merge", "refs/heads/feature"],
        );
    }
}

#[test]
fn a_pull_request_from_another_fork_with_the_same_branch_leaves_the_worktree_alone() {
    let scratch = Scratch::new("fork");
    scratch.track_fork("dev");
    scratch.merged_from("other", "feature", &scratch.head(&scratch.feature()));
    assert_eq!(scratch.clean_from_main(&[]), "");
    assert!(scratch.feature().exists());
    assert_eq!(scratch.branches(), "feature\ntrunk\n");
}

#[test]
fn the_pull_requests_last_head_is_fetched_from_github() {
    let scratch = Scratch::new("fetched");
    let before = scratch.head(&scratch.feature());
    let last = scratch.pull_head_on_remote();
    assert_ne!(last, before);
    scratch.merged("feature", &last);
    let printed = scratch.clean_from_main(&[]);
    assert!(printed.starts_with("Removed "), "{printed}");
    assert!(!scratch.feature().exists());
}

#[test]
fn a_dry_run_doesnt_fetch() {
    let scratch = Scratch::new("dry-run-fetch");
    let last = scratch.pull_head_on_remote();
    scratch.merged("feature", &last);
    let printed = scratch.clean_from_main(&["--dry-run"]);
    let short = &last[..12];
    scratch.assert_kept(
        &printed,
        &format!(
            "the pull request's last head {short} isn't in this clone, and a dry run doesn't fetch it."
        ),
    );
    assert!(!scratch.main().join(".git/FETCH_HEAD").exists());
}

#[test]
fn a_pull_request_from_the_fork_the_branch_tracks_removes_the_worktree() {
    let scratch = Scratch::new("own-fork");
    scratch.track_fork("dev");
    scratch.merged_from("dev", "feature", &scratch.head(&scratch.feature()));
    let printed = scratch.clean_from_main(&[]);
    assert!(printed.starts_with("Removed "), "{printed}");
    assert!(!scratch.feature().exists());
    assert_eq!(scratch.branches(), "trunk\n");
}

#[test]
fn a_pull_request_from_a_fork_of_a_branch_without_an_upstream_leaves_the_worktree_alone() {
    let scratch = Scratch::new("no-upstream");
    scratch.merged_from("dev", "feature", &scratch.head(&scratch.feature()));
    assert_eq!(scratch.clean_from_main(&[]), "");
    assert!(scratch.feature().exists());
}

#[test]
fn a_pull_request_from_the_fork_the_branch_is_pushed_to_removes_the_worktree() {
    let scratch = Scratch::new("push-remote");
    scratch.track_fork("Azure");
    scratch.add_fork("mine", "dev");
    scratch.git(
        &scratch.main(),
        &["config", "branch.feature.pushRemote", "mine"],
    );
    scratch.merged_from("dev", "feature", &scratch.head(&scratch.feature()));
    let printed = scratch.clean_from_main(&[]);
    assert!(printed.starts_with("Removed "), "{printed}");
    assert!(!scratch.feature().exists());
}

#[test]
fn a_worktree_with_an_ignored_bin_folder_is_kept() {
    let scratch = Scratch::new("bin");
    scratch.feature_merged();
    fs::create_dir_all(scratch.feature().join("tools/bin")).expect("the folder is created");
    fs::write(scratch.feature().join("tools/bin/x"), "made by hand\n")
        .expect("the file is written");
    let printed = scratch.clean_from_main(&[]);
    scratch.assert_kept(
        &printed,
        "it has ignored files that aren't build output: tools/bin/.",
    );
}

#[test]
fn a_pull_request_from_the_fork_of_the_default_push_remote_removes_the_worktree() {
    let scratch = Scratch::new("push-default");
    scratch.track_fork("Azure");
    scratch.add_fork("mine", "dev");
    scratch.git(&scratch.main(), &["config", "remote.pushDefault", "mine"]);
    scratch.merged_from("dev", "feature", &scratch.head(&scratch.feature()));
    let printed = scratch.clean_from_main(&[]);
    assert!(printed.starts_with("Removed "), "{printed}");
    assert!(!scratch.feature().exists());
}

#[test]
fn the_fork_is_read_from_the_address_git_pushes_to() {
    let scratch = Scratch::new("push-instead-of");
    let main = scratch.main();
    scratch.git(
        &main,
        &[
            "remote",
            "add",
            "mine",
            "https://example.com/dev/double.git",
        ],
    );
    scratch.git(
        &main,
        &[
            "config",
            "url.https://github.com/dev/.pushInsteadOf",
            "https://example.com/dev/",
        ],
    );
    scratch.git(&main, &["config", "branch.feature.pushRemote", "mine"]);
    scratch.merged_from("dev", "feature", &scratch.head(&scratch.feature()));
    let printed = scratch.clean_from_main(&[]);
    assert!(printed.starts_with("Removed "), "{printed}");
    assert!(!scratch.feature().exists());
}
