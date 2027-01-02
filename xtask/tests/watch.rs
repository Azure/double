//! Tests for `cargo xtask watch`, which starts the pull request watcher, the pull request fixer, or
//! a human review session.
//!
//! [A stand-in](support/watch_stand_in.rs) for Cargo, Git, the watcher, the fixer, and the agent
//! programs records how each was started, so no test builds a factory program, calls GitHub, or
//! starts an agent. Its Git lists no linked worktree, so the cleanup of merged worktrees calls
//! GitHub for none.

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

/// A home folder, a cache folder, and a folder of stand-ins, removed when dropped.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("watch-{name}-{}", process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("a stale scratch directory is removed");
        }
        for folder in ["programs", "built", "home", "cache"] {
            fs::create_dir_all(dir.join(folder)).expect("the folder is created");
        }
        let scratch = Self { dir };
        scratch.compile();
        scratch
    }

    /// Compiles the stand-in, and gives it the name of each program. The names are links, because
    /// Linux refuses to run a file that this process may still hold open after it copied it.
    fn compile(&self) {
        let programs = self.dir.join("programs");
        let program = |name: &str| programs.join(format!("{name}{EXE_SUFFIX}"));
        let built = Command::new("rustc")
            .args(["--edition", "2024", "-o"])
            .arg(program("cargo"))
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/watch_stand_in.rs"))
            .output()
            .expect("rustc starts");
        assert!(built.status.success(), "{}", stderr(&built));
        let link = |to: PathBuf| fs::hard_link(program("cargo"), to).expect("the link is made");
        link(program("git"));
        link(self.built("pr-watch"));
        link(self.built("pr-fix"));
        link(self.built("human-review"));
        link(program("copilot"));
        link(program("claude"));
    }

    fn built(&self, name: &str) -> PathBuf {
        self.dir.join("built").join(format!("{name}{EXE_SUFFIX}"))
    }

    /// The task with `args`, in a checkout that Git says is on `main`. Cargo's build reports the
    /// program that `args` starts.
    fn command(&self, args: &[&str]) -> Command {
        let programs = self.dir.join("programs");
        let message = serde_json::json!({
            "reason": "compiler-artifact",
            "target": { "name": args[0] },
            "executable": self.built(args[0]),
        });
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command
            .arg("watch")
            .args(args)
            .env("HOME", self.dir.join("home"))
            .env("USERPROFILE", self.dir.join("home"))
            .env("XDG_CACHE_HOME", self.dir.join("cache"))
            .env("CARGO", programs.join(format!("cargo{EXE_SUFFIX}")))
            .env("PATH", &programs)
            .env("STAND_IN_DIR", &self.dir)
            .env("STAND_IN_BRANCH", "main")
            .env("STAND_IN_MESSAGE", message.to_string());
        command
    }

    fn start(&self, args: &[&str]) {
        let output = self.command(args).output().expect("the task starts");
        assert!(output.status.success(), "{}", stderr(&output));
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.join(name)).expect("the record is read")
    }

    /// The state folder of `program` with `agent`.
    fn state(&self, program: &str, agent: &str) -> PathBuf {
        self.dir
            .join("cache")
            .join("azure-double")
            .join(program)
            .join(agent)
    }

    /// What a started program records after its arguments.
    fn place(&self) -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the crate is in the workspace");
        format!(
            "in {}\npath {}",
            root.display(),
            self.dir.join("built").display()
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn wrong_arguments_print_the_usage() {
    let scratch = Scratch::new("usage");
    let output = scratch.command(&["pr-watch"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).starts_with("Usage: cargo xtask watch"));
}

#[test]
fn the_pull_request_watcher_starts_with_an_agent_program() {
    let scratch = Scratch::new("pr-watch");
    for agent in ["copilot", "claude"] {
        scratch.start(&["pr-watch", agent]);
        let state = scratch.state("pr-watch", agent);
        assert_eq!(
            scratch.read("record"),
            format!(
                "watch\n--state\n{}\n--\n{agent}\n{}",
                state.display(),
                scratch.place()
            )
        );
    }
    assert_eq!(
        scratch.read("build"),
        "build --locked -p factory-pr-watch -p factory-pr-dispatch -p factory-runner \
         -p factory-prompts-check -p factory-contribution-review-check \
         --message-format json-render-diagnostics"
    );
}

#[test]
fn the_pull_request_fixer_starts_with_its_own_state_and_options() {
    let scratch = Scratch::new("pr-fix");
    scratch.start(&["pr-fix", "copilot", "--skip", "1129"]);
    let state = scratch.state("pr-fix", "copilot");
    assert_eq!(
        scratch.read("record"),
        format!(
            "watch\n--state\n{}\n--skip\n1129\n--\ncopilot\n{}",
            state.display(),
            scratch.place()
        )
    );
    assert_eq!(
        scratch.read("build"),
        "build --locked -p factory-pr-fix --message-format json-render-diagnostics"
    );
    assert_eq!(
        scratch.read("calls"),
        "git worktree list --porcelain\nwatcher\n"
    );
}

#[test]
fn a_human_review_session_starts_the_agent_program_with_a_prompt_and_its_options() {
    let scratch = Scratch::new("human-review");
    let prompt = "Walk me through the pull requests that need a human review. Follow the \
                  human-review skill in factory/skills/human-review/SKILL.md of this checkout. \
                  The human-review program is built and on PATH.";
    for (agent, first) in [("copilot", "--interactive\n"), ("claude", "")] {
        scratch.start(&["human-review", agent, "--model", "a-model"]);
        assert_eq!(
            scratch.read("record"),
            format!("{first}{prompt}\n--model\na-model\n{}", scratch.place())
        );
    }
    assert_eq!(
        scratch.read("build"),
        "build --locked -p factory-human-review --message-format json-render-diagnostics"
    );
    assert_eq!(scratch.read("calls"), "watcher\nwatcher\n");
}

#[test]
fn an_agent_program_that_isnt_installed_is_named() {
    let scratch = Scratch::new("no-agent");
    let claude = format!("claude{EXE_SUFFIX}");
    fs::remove_file(scratch.dir.join("programs").join(claude)).unwrap();
    let output = scratch
        .command(&["human-review", "claude"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("Could not start claude: "),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_checkout_off_main_starts_nothing() {
    let scratch = Scratch::new("branch");
    for (program, branch, on) in [
        ("pr-watch", "someone/change", "the branch someone/change"),
        ("pr-watch", "", "no branch"),
        (
            "human-review",
            "someone/change",
            "the branch someone/change",
        ),
    ] {
        let output = scratch
            .command(&[program, "copilot"])
            .env("STAND_IN_BRANCH", branch)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains(on), "{}", stderr(&output));
        assert!(!scratch.dir.join("build").exists());
        assert!(!scratch.dir.join("record").exists());
    }
}

#[test]
fn without_a_cache_folder_nothing_starts() {
    let scratch = Scratch::new("no-cache");
    let output = scratch
        .command(&["pr-fix", "claude"])
        .env("XDG_CACHE_HOME", "cache")
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("has no cache folder"),
        "{}",
        stderr(&output)
    );
    assert!(!scratch.dir.join("build").exists());
    assert!(!scratch.dir.join("record").exists());
}

#[test]
fn a_watcher_that_fails_fails_the_task() {
    let scratch = Scratch::new("fails");
    let output = scratch
        .command(&["pr-watch", "claude"])
        .env("STAND_IN_EXIT", "3")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let ends = if cfg!(windows) {
        "pr-watch ended with exit code: 3."
    } else {
        "pr-watch ended with exit status: 3."
    };
    assert!(stderr(&output).contains(ends), "{}", stderr(&output));
}

#[test]
fn merged_worktrees_are_cleaned_up_before_the_watcher_starts() {
    let scratch = Scratch::new("cleanup");
    scratch.start(&["pr-watch", "copilot"]);
    assert_eq!(
        scratch.read("calls"),
        "git worktree list --porcelain\nwatcher\n"
    );
}

#[test]
fn a_cleanup_that_fails_doesnt_stop_the_watcher() {
    let scratch = Scratch::new("cleanup-fails");
    let output = scratch
        .command(&["pr-watch", "claude"])
        .env("STAND_IN_WORKTREES_EXIT", "128")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("Could not clean up merged worktrees: git worktree list"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        scratch.read("calls"),
        "git worktree list --porcelain\nwatcher\n"
    );
}
