//! Tests for `cargo xtask hooks`, which turns on the repository's hooks.
//!
//! Each test runs the task in its own small repository inside the test run's temporary
//! directory. Git reads only a scratch global configuration there, so the contributor's own Git
//! setup doesn't change the result and is never changed.

#[path = "support/executable.rs"]
mod executable;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

/// A repository with a hook to turn on and a scratch global configuration, removed when dropped.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("hooks-task-{name}-{}", process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("a stale scratch directory is removed");
        }
        let scratch = Self { dir };
        fs::create_dir_all(scratch.repository().join(".githooks"))
            .expect("the scratch repository is created");
        scratch.write("global", "");
        scratch.write("clone/.githooks/pre-commit", "#!/bin/sh\n");
        scratch.git(["init", "--quiet", "--template="]);
        scratch
    }

    fn repository(&self) -> PathBuf {
        self.dir.join("clone")
    }

    /// Writes a file by its path from the scratch directory.
    fn write(&self, path: &str, contents: &str) {
        let file = self.dir.join(path);
        fs::create_dir_all(file.parent().expect("the file is in a folder"))
            .expect("the folder is created");
        fs::write(file, contents).expect("the file is written");
    }

    fn command(&self, program: impl AsRef<OsStr>, current: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(current)
            .env("GIT_CONFIG_GLOBAL", self.dir.join("global"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE");
        command
    }

    fn git<const N: usize>(&self, args: [&str; N]) {
        let output = self
            .command("git", &self.repository())
            .args(args)
            .output()
            .expect("git starts");
        assert!(output.status.success(), "git {args:?}:\n{}", text(&output));
    }

    /// Commits in `current`, which runs the hooks that Git finds there.
    fn commit(&self, current: &Path) -> Output {
        self.command("git", current)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false", "commit", "--quiet"])
            .args(["--allow-empty", "--message=Change"])
            .output()
            .expect("git starts")
    }

    /// Makes a first commit and a linked worktree beside the clone.
    fn link_worktree(&self) {
        self.git([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--no-verify",
            "--allow-empty",
            "--message=Start",
        ]);
        self.git(["worktree", "add", "--quiet", "../linked"]);
    }

    fn hooks(&self, current: &Path) -> Output {
        self.command(env!("CARGO_BIN_EXE_xtask"), current)
            .arg("hooks")
            .output()
            .expect("xtask starts")
    }

    /// The clone's own `core.hooksPath`, or none when its configuration doesn't set it.
    fn local_hooks_path(&self) -> Option<String> {
        let output = self
            .command("git", &self.repository())
            .args(["config", "--local", "--get", "core.hooksPath"])
            .output()
            .expect("git starts");
        output.status.success().then(|| {
            String::from_utf8_lossy(&output.stdout)
                .trim_end()
                .to_owned()
        })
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
fn turns_the_hook_on_once() {
    let scratch = Scratch::new("on");

    let first = scratch.hooks(&scratch.repository());
    assert!(first.status.success(), "{}", text(&first));
    assert_eq!(
        text(&first),
        "The pre-commit hook is on for this clone and its worktrees.\n"
    );
    assert_eq!(scratch.local_hooks_path().as_deref(), Some(".githooks"));

    let second = scratch.hooks(&scratch.repository());
    assert!(second.status.success(), "{}", text(&second));
    assert_eq!(text(&second), "The pre-commit hook is already on.\n");
}

#[test]
fn a_linked_worktree_turns_the_hook_on_for_the_clone() {
    let scratch = Scratch::new("worktree");
    for (key, value) in [
        ("user.name", "dev"),
        ("user.email", "dev@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        scratch.git(["config", "--local", key, value]);
    }
    scratch.git(["add", "--all"]);
    scratch.git(["commit", "--quiet", "--message", "Start"]);
    scratch.git(["worktree", "add", "--quiet", "../linked"]);

    let output = scratch.hooks(&scratch.dir.join("linked"));

    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(scratch.local_hooks_path().as_deref(), Some(".githooks"));
}

#[test]
fn keeps_a_hooks_path_that_is_already_set() {
    for (name, local) in [("local", true), ("global", false)] {
        let scratch = Scratch::new(name);
        if local {
            scratch.git(["config", "--local", "core.hooksPath", "my-hooks"]);
        } else {
            scratch.write("global", "[core]\n\thooksPath = my-hooks\n");
        }

        let output = scratch.hooks(&scratch.repository());

        let text = text(&output);
        assert!(!output.status.success(), "{text}");
        assert!(
            text.contains("core.hooksPath is already set to my-hooks."),
            "{text}"
        );
        assert!(text.contains("The task changed nothing"), "{text}");
        assert_eq!(
            scratch.local_hooks_path().as_deref(),
            local.then_some("my-hooks")
        );
    }
}

#[test]
fn keeps_a_hook_in_the_default_directory() {
    let scratch = Scratch::new("installed");
    scratch.write("clone/.git/hooks/pre-push.sample", "#!/bin/sh\n");
    executable::write_executable(
        &scratch.repository().join(".git/hooks/pre-push"),
        "#!/bin/sh\n",
    );

    let output = scratch.hooks(&scratch.repository());

    let text = text(&output);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("would turn off the hook"), "{text}");
    assert!(text.contains("pre-push."), "{text}");
    // There is no pre-commit hook to edit, so the message says where to create one.
    assert!(
        text.contains("the shell script `pre-commit` in ") && text.contains(".git/hooks:\n"),
        "{text}"
    );
    assert!(
        text.contains("If there is no such file, create it"),
        "{text}"
    );
    assert!(text.contains("Leave the other hooks there"), "{text}");
    assert_eq!(
        fs::read_to_string(scratch.repository().join(".git/hooks/pre-push"))
            .expect("the hook stays"),
        "#!/bin/sh\n"
    );
    assert_eq!(scratch.local_hooks_path(), None);
}

#[test]
fn counts_each_spelling_of_the_hook_directory_as_on() {
    let scratch = Scratch::new("spelling");
    for value in ["./.githooks", ".githooks/"] {
        scratch.git(["config", "--local", "core.hooksPath", value]);

        let output = scratch.hooks(&scratch.repository());

        assert!(output.status.success(), "{value}: {}", text(&output));
        assert_eq!(text(&output), "The pre-commit hook is already on.\n");
        assert_eq!(scratch.local_hooks_path().as_deref(), Some(value));
    }
}

#[test]
fn ignores_files_that_git_does_not_run() {
    let scratch = Scratch::new("ignored");
    scratch.write("clone/.git/hooks/.DS_Store", "");
    // Only Unix tells a file Git runs from one it doesn't by its mode.
    #[cfg(unix)]
    scratch.write("clone/.git/hooks/pre-push", "#!/bin/sh\n");

    let output = scratch.hooks(&scratch.repository());

    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(scratch.local_hooks_path().as_deref(), Some(".githooks"));
}

#[test]
fn the_line_to_add_to_a_shared_hook_runs_the_hook_of_this_clone_only() {
    // The clone's path holds each kind of character that the line has to quote.
    let scratch = Scratch::new("chain it's $HOME `id`");
    let shared = scratch.dir.join("shared");
    let setting = shared.to_str().expect("the scratch path is UTF-8");
    scratch.git(["config", "--global", "core.hooksPath", setting]);
    let message = text(&scratch.hooks(&scratch.repository()));
    let line = message
        .lines()
        .find(|line| line.starts_with("  h="))
        .expect("the message gives the line to add");
    // Git runs the hook with its own shell, which needn't be on PATH.
    fs::create_dir(&shared).expect("the folder is created");
    executable::write_executable(&shared.join("pre-commit"), &format!("#!/bin/sh\n{line}\n"));
    let fails = |current: &Path, mark: &str| {
        let output = scratch.commit(current);
        assert!(!output.status.success(), "{mark}: {}", text(&output));
        assert!(text(&output).contains(mark), "{mark}: {}", text(&output));
    };
    let passes = |current: &Path| {
        let output = scratch.commit(current);
        assert!(output.status.success(), "{}", text(&output));
        assert_eq!(text(&output), "");
    };

    scratch.link_worktree();
    scratch.write(
        "clone/.githooks/pre-commit",
        "echo clone hook >&2\nexit 3\n",
    );
    scratch.write(
        "linked/.githooks/pre-commit",
        "echo linked hook >&2\nexit 5\n",
    );
    fails(&scratch.repository(), "clone hook");
    fails(&scratch.dir.join("linked"), "linked hook");

    scratch.git(["init", "--quiet", "--template=", "../other"]);
    scratch.write(
        "other/.githooks/pre-commit",
        "echo other hook >&2\nexit 4\n",
    );
    passes(&scratch.dir.join("other"));

    fs::remove_file(scratch.repository().join(".githooks/pre-commit"))
        .expect("the hook is removed");
    passes(&scratch.repository());
}

#[test]
fn keeps_an_absolute_path_to_one_checkout_and_says_what_runs_it() {
    let scratch = Scratch::new("absolute");
    scratch.link_worktree();
    executable::write_executable(
        &scratch.repository().join(".githooks/pre-commit"),
        "#!/bin/sh\necho clone hook >&2\n",
    );
    scratch.write("linked/.githooks/pre-commit", "#!/bin/sh\n");
    let linked = scratch.dir.join("linked");
    let setting = scratch.repository().join(".githooks");
    let setting = setting.to_str().expect("the scratch path is UTF-8");
    scratch.git(["config", "--local", "core.hooksPath", setting]);

    for current in [scratch.repository(), linked.clone()] {
        let output = scratch.hooks(&current);

        let text = text(&output);
        assert!(output.status.success(), "{text}");
        assert!(text.contains("names one checkout's directory"), "{text}");
        assert!(text.contains("not each worktree's own copy"), "{text}");
        assert_eq!(scratch.local_hooks_path().as_deref(), Some(setting));
    }
    // What the message says: the linked worktree runs the main checkout's hook.
    let output = scratch.commit(&linked);
    assert_eq!(text(&output), "clone hook\n");
}

/// The stand-in is a shell script, which only Unix runs under the name `git`.
#[cfg(unix)]
#[test]
fn gives_no_line_to_add_with_a_git_older_than_2_31() {
    let scratch = Scratch::new("old-git");
    scratch.git(["config", "--local", "core.hooksPath", "my-hooks"]);
    fs::create_dir(scratch.dir.join("old")).expect("the folder is created");
    // An older Git prints an option it doesn't know back, then answers the rest.
    executable::write_executable(
        &scratch.dir.join("old/git"),
        "#!/bin/sh\n\
         for argument; do\n\
         if [ \"$argument\" = --path-format=absolute ]; then\n\
         printf '%s\\n' \"$argument\" .git\n\
         exit 0\n\
         fi\n\
         done\n\
         PATH=${PATH#*:}\n\
         exec git \"$@\"\n",
    );

    // The shell puts the stand-in first on PATH, and the stand-in takes it off again.
    let output = scratch
        .command("sh", &scratch.repository())
        .args(["-c", r#"PATH="$1:$PATH" exec "$2" hooks"#, "sh"])
        .arg(scratch.dir.join("old"))
        .arg(env!("CARGO_BIN_EXE_xtask"))
        .output()
        .expect("the shell starts");

    assert!(!output.status.success());
    assert_eq!(
        text(&output),
        "core.hooksPath is already set to my-hooks.\n\
         The task changed nothing. It needs Git 2.31 or later.\n"
    );
}

#[test]
fn needs_the_repository_hook() {
    let scratch = Scratch::new("missing");
    fs::remove_file(scratch.repository().join(".githooks/pre-commit"))
        .expect("the hook is removed");

    let output = scratch.hooks(&scratch.repository());

    assert!(!output.status.success());
    assert_eq!(
        text(&output),
        "This repository has no .githooks/pre-commit hook.\n"
    );
    assert_eq!(scratch.local_hooks_path(), None);
}
