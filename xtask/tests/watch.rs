//! Tests for `cargo xtask watch`, which starts the pull request watcher or writes a shortcut
//! to it.
//!
//! [A stand-in](support/watch_stand_in.rs) for Cargo, Git, and the watcher records how each was
//! started, so no test builds a factory program, calls GitHub, or starts an agent.

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

/// A home folder and a folder of stand-ins, removed when dropped.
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
        for folder in ["programs", "built", "home"] {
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
        link(self.built());
    }

    fn built(&self) -> PathBuf {
        self.dir.join("built").join(format!("pr-watch{EXE_SUFFIX}"))
    }

    /// The task with `args`, in a checkout that Git says is on `main`.
    fn command(&self, args: &[&str]) -> Command {
        let programs = self.dir.join("programs");
        let message = serde_json::json!({
            "reason": "compiler-artifact",
            "target": { "name": "pr-watch" },
            "executable": self.built(),
        });
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command
            .arg("watch")
            .args(args)
            .env("HOME", self.dir.join("home"))
            .env("USERPROFILE", self.dir.join("home"))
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
        let state = scratch.dir.join("home").join(format!("pr-watch-{agent}"));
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
fn a_checkout_off_main_starts_nothing() {
    let scratch = Scratch::new("branch");
    for (branch, on) in [
        ("someone/change", "the branch someone/change"),
        ("", "no branch"),
    ] {
        let output = scratch
            .command(&["pr-watch", "copilot"])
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

/// Opens each shortcut the way its system does, from another folder: macOS runs the file, and
/// Windows gives it to `cmd`.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_shortcut_runs_the_task_in_its_checkout() {
    let scratch = Scratch::new("shortcut");
    let desktop = scratch.dir.join("a desktop");
    fs::create_dir(&desktop).unwrap();
    let extension = if cfg!(windows) { "cmd" } else { "command" };
    for agent in ["copilot", "claude"] {
        let written = scratch
            .command(&["pr-watch", agent, "--shortcut"])
            .arg(&desktop)
            .output()
            .unwrap();
        assert!(written.status.success(), "{}", stderr(&written));
        let file = desktop.join(format!("azure-double-pr-watch-{agent}.{extension}"));
        assert_eq!(
            String::from_utf8_lossy(&written.stdout).trim_end(),
            format!("The shortcut is {}.", file.display())
        );

        let opened = Command::new(&file)
            .current_dir(&desktop)
            .env("PATH", scratch.dir.join("programs"))
            .env("STAND_IN_DIR", &scratch.dir)
            .stdin(process::Stdio::null())
            .output()
            .unwrap();
        assert!(opened.status.success(), "{}", stderr(&opened));
        let record = scratch.read("record");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let expected = format!("xtask\nwatch\npr-watch\n{agent}\nin {}\n", root.display());
        assert!(record.starts_with(&expected), "{record}");
    }
}

/// Runs the shortcut of a checkout whose path has a `!` and a `%`, on a drive and on a network share,
/// from a Command Prompt with command extensions off and delayed expansion on. The share is the
/// drive's own, which only an administrator can read, as on GitHub's runners, so without it the
/// test covers the drive alone.
#[cfg(windows)]
#[test]
fn a_shortcut_finds_a_checkout_at_an_unusual_path() {
    let scratch = Scratch::new("unusual");
    let desktop = scratch.dir.join("a desktop");
    let name = "my!own!100% checkout";
    let checkout = scratch.dir.join(name);
    fs::create_dir(&desktop).unwrap();
    fs::create_dir(&checkout).unwrap();
    let args = ["pr-watch", "copilot", "--shortcut"];
    let written = scratch.command(&args).arg(&desktop).output().unwrap();
    assert!(written.status.success(), "{}", stderr(&written));
    let file = desktop.join("azure-double-pr-watch-copilot.cmd");
    let text = fs::read_to_string(&file).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let held = root.to_str().unwrap().replace('%', "%%");
    assert!(text.contains(&held), "{text}");

    let local = checkout.to_str().unwrap();
    let share = format!(r"\\localhost\{}", local.replacen(':', "$", 1));
    let shared = fs::metadata(&share).is_ok();
    println!("The network share {share} can be read: {shared}.");
    for path in [Some(local), shared.then_some(share.as_str())]
        .into_iter()
        .flatten()
    {
        fs::write(&file, text.replace(&held, &path.replace('%', "%%"))).unwrap();
        let _ = fs::remove_file(scratch.dir.join("record"));
        let opened = Command::new("cmd")
            .args(["/d", "/e:off", "/v:on", "/c"])
            .arg(&file)
            .current_dir(&desktop)
            .env("PATH", scratch.dir.join("programs"))
            .env("STAND_IN_DIR", &scratch.dir)
            .stdin(process::Stdio::null())
            .output()
            .unwrap();
        assert!(opened.status.success(), "{}", stderr(&opened));
        let record = scratch.read("record");
        let place = record
            .lines()
            .find_map(|line| line.strip_prefix("in "))
            .unwrap();
        if path == local {
            assert_eq!(place, local);
        } else {
            assert!(place.ends_with(name), "{place}");
            assert_ne!(place, local);
            // The drive letter that the share had is free again.
            assert!(!Path::new(place).exists(), "{place}");
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_shortcut_needs_a_folder_that_exists() {
    let scratch = Scratch::new("no-folder");
    let output = scratch
        .command(&["pr-watch", "copilot", "--shortcut"])
        .arg(scratch.dir.join("missing"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("is not a folder"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_shortcut_goes_to_the_desktop_without_a_folder() {
    let scratch = Scratch::new("desktop");
    let desktop = scratch.dir.join("home/Desktop");
    fs::create_dir(&desktop).unwrap();
    scratch.start(&["pr-watch", "copilot", "--shortcut"]);
    assert!(
        desktop
            .join("azure-double-pr-watch-copilot.command")
            .is_file()
    );
}

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn another_system_gets_no_shortcut() {
    let scratch = Scratch::new("no-shortcut");
    let output = scratch
        .command(&["pr-watch", "copilot", "--shortcut"])
        .arg(&scratch.dir)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("works on macOS and Windows"));
}
