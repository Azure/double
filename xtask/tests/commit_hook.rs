//! Tests for the pre-commit hook in `.githooks/pre-commit`.
//!
//! Each test commits in its own small repository inside the test run's temporary
//! directory. The repository holds one crate under this workspace's lint levels
//! and lint configuration, so the hook applies the workspace's rules without
//! building the workspace. It also holds a stand-in `xtask` crate that takes
//! the place of the content rules, which `xtask/tests/lint_content.rs` tests,
//! so the hook's tests build no real task. Only that repository's
//! configuration enables the hook, so the contributor's own Git configuration
//! never changes.

#[cfg(unix)]
#[path = "support/executable.rs"]
mod executable;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const PASSED: &str = "pre-commit: rustfmt, Clippy, and the content rules passed";

/// What the stand-in `xtask` prints, with its arguments.
const STAND_IN: &str = "stand-in xtask: lint --staged";

/// A staged file that makes the stand-in `xtask` fail.
const FAIL_CONTENT: &str = "content-rules-fail";

/// The stand-in `xtask`, which prints its arguments. It fails when its current
/// directory holds [`FAIL_CONTENT`], or when that directory isn't the
/// repository's root, which holds `.git` and the staged copy doesn't.
const XTASK: &str = "//! Stands in for the workspace's development tasks.\n\
                     \n\
                     use std::io::{self, Write};\n\
                     use std::path::Path;\n\
                     use std::process::ExitCode;\n\
                     \n\
                     #[expect(clippy::disallowed_methods, reason = \"tooling reads its command line\")]\n\
                     fn main() -> ExitCode {\n    \
                         let args: Vec<String> = std::env::args().skip(1).collect();\n    \
                         let _ = writeln!(io::stderr(), \"stand-in xtask: {}\", args.join(\" \"));\n    \
                         if !Path::new(\".git\").exists() {\n        \
                             let _ = writeln!(io::stderr(), \"stand-in xtask: not at the root\");\n        \
                             ExitCode::FAILURE\n    \
                         } else if Path::new(\"content-rules-fail\").exists() {\n        \
                             ExitCode::FAILURE\n    \
                         } else if args.first().is_some_and(|task| task == \"screenshots\")\n        \
                             && Path::new(\"screenshots-fail\").exists()\n    \
                         {\n        \
                             ExitCode::FAILURE\n    \
                         } else {\n        \
                             ExitCode::SUCCESS\n    \
                         }\n\
                     }\n";

/// Where the small repository keeps its one crate.
const MEMBER: &str = "crates/azure-double";

/// A small repository with the hook enabled, removed when dropped.
struct ScratchClone {
    dir: PathBuf,
}

impl ScratchClone {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the xtask crate sits in the workspace root");
        let dir = temp_dir().join(format!("commit-hook-{name}-{}", process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("a stale scratch clone is removed");
        }
        let clone = Self { dir };
        // The hook checks whatever workspace is staged, so the test stages a small one. Its
        // manifest ends with this workspace's package settings and lint levels, and the lint
        // configuration files are this workspace's own.
        let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("the manifest is read");
        // Profile overrides name packages the small workspace doesn't have.
        let shared = manifest
            .find("[workspace.package]")
            .map(|at| &manifest[at..])
            .map(|rest| rest.find("\n[profile").map_or(rest, |end| &rest[..=end]))
            .expect("the manifest sets the workspace's package and lints");
        let member = clone.dir.join(MEMBER);
        fs::create_dir_all(member.join("src")).expect("the member is created");
        fs::create_dir_all(member.join("tests")).expect("the member's tests are created");
        clone.write(
            "Cargo.toml",
            &format!(
                "[workspace]\nmembers = [\"{MEMBER}\", \"xtask\"]\nresolver = \"3\"\n\n{shared}"
            ),
        );
        clone.write(
            &format!("{MEMBER}/Cargo.toml"),
            "[package]\nname = \"azure-double\"\nversion = \"0.0.0\"\nedition.workspace = true\n\
             publish.workspace = true\n\n[lints]\nworkspace = true\n",
        );
        clone.write(
            &format!("{MEMBER}/src/lib.rs"),
            "//! A crate to commit into.\n",
        );
        fs::create_dir_all(clone.dir.join("xtask/src")).expect("the stand-in xtask is created");
        clone.write(
            "xtask/Cargo.toml",
            "[package]\nname = \"xtask\"\nversion = \"0.0.0\"\nedition.workspace = true\n\
             publish.workspace = true\n\n[lints]\nworkspace = true\n",
        );
        clone.write("xtask/src/main.rs", XTASK);
        clone.write(".gitignore", "/target\n");
        for file in ["clippy.toml", "rustfmt.toml", "rust-toolchain.toml"] {
            fs::copy(root.join(file), clone.dir.join(file)).expect("the configuration is copied");
        }
        // The hook passes `--locked`, so the lockfile is committed with the workspace.
        let locked = Command::new(env!("CARGO"))
            .args(["generate-lockfile", "--offline"])
            .current_dir(&clone.dir)
            .output()
            .expect("cargo starts");
        assert!(locked.status.success(), "{}", text(&locked));
        succeed(git(&clone.dir, ["init", "--quiet"]));
        // The working tree's hook, so the test covers uncommitted edits to it.
        let hooks = clone.dir.join(".githooks");
        fs::create_dir_all(&hooks).expect("the hook directory is created");
        fs::copy(
            root.join(".githooks").join("pre-commit"),
            hooks.join("pre-commit"),
        )
        .expect("the hook is copied");
        for (key, value) in [
            ("core.hooksPath", ".githooks"),
            ("user.name", "dev"),
            ("user.email", "dev@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            clone.git_ok(["config", "--local", key, value]);
        }
        clone.git_ok(["add", "--all"]);
        succeed(git(
            &clone.dir,
            ["commit", "--quiet", "--no-verify", "--message", "Start"],
        ));
        clone
    }

    fn git_ok<I, S>(&self, args: I) -> String
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let output = succeed(git(&self.dir, args));
        String::from_utf8(output.stdout).expect("Git output is UTF-8")
    }

    fn head(&self) -> String {
        self.git_ok(["rev-parse", "HEAD"])
    }

    /// Writes `contents` to `path` in the working tree without staging it.
    fn write(&self, path: &str, contents: &str) {
        fs::write(self.dir.join(path), contents).expect("the file is written");
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.dir.join(path)).expect("the file is readable")
    }

    /// Writes and stages `path`, then commits.
    fn commit(&self, path: &str, contents: &str) -> Output {
        self.write(path, contents);
        self.git_ok(["add", path]);
        self.commit_staged()
    }

    fn commit_staged(&self) -> Output {
        self.commit_command().output().expect("git commit starts")
    }

    /// Builds `git commit` without `CARGO_BUILD_WARNINGS`, so the hook's own
    /// `-D warnings` decides whether a warning stops the commit.
    fn commit_command(&self) -> Command {
        let mut command = git(&self.dir, ["commit", "--quiet", "--message", "Add a test"]);
        command.env_remove("CARGO_BUILD_WARNINGS");
        command
    }

    /// Runs `git commit` with `CARGO_TARGET_DIR` set to `target`.
    fn commit_with_target_dir(&self, target: &Path) -> Output {
        self.commit_command()
            .env("CARGO_TARGET_DIR", target)
            .output()
            .expect("git commit starts")
    }

    /// Names the entries in the clone's `target` directory.
    fn build_dirs(&self) -> Vec<String> {
        entries(&self.dir.join("target"))
    }
}
impl Drop for ScratchClone {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn temp_dir() -> &'static Path {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
}

fn git<I, S>(dir: &Path, args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE");
    command
}

fn succeed(mut command: Command) -> Output {
    let output = command.output().expect("git starts");
    assert!(
        output.status.success(),
        "{command:?} failed:\n{}",
        text(&output)
    );
    output
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

const LOCKED: &str = "//! A counter shared behind a lock.\n\
                      \n\
                      use std::sync::Mutex;\n\
                      \n\
                      #[test]\n\
                      fn counter_starts_at_zero() {\n    \
                          let counter = Mutex::new(0_u32);\n    \
                          assert_eq!(*counter.lock().unwrap(), 0);\n\
                      }\n";

const CLEAN: &str = "//! A length check.\n\
                     \n\
                     #[test]\n\
                     fn length_of_one_character() {\n    \
                         assert_eq!(\"a\".len(), 1);\n\
                     }\n";

#[test]
fn hook_rejects_linted_pattern() {
    let clone = ScratchClone::new("linted");
    let before = clone.head();

    let output = clone.commit("crates/azure-double/tests/shared_counter.rs", LOCKED);

    let text = text(&output);
    assert!(!output.status.success(), "the commit succeeded:\n{text}");
    assert!(text.contains("disallowed_types"), "{text}");
    assert_eq!(clone.head(), before);
}

#[test]
fn hook_rejects_unformatted_code() {
    let clone = ScratchClone::new("unformatted");
    let before = clone.head();

    let output = clone.commit(
        "crates/azure-double/tests/length.rs",
        "//! A length check.\n\n#[test]\nfn length_of_one_character(){assert_eq!(\"a\".len(),1);}\n",
    );

    let text = text(&output);
    assert!(!output.status.success(), "the commit succeeded:\n{text}");
    assert!(text.contains("Diff in"), "{text}");
    assert_eq!(clone.head(), before);
}

#[test]
fn hook_accepts_clean_change() {
    let clone = ScratchClone::new("clean");
    let before = clone.head();

    let output = clone.commit("crates/azure-double/tests/length.rs", CLEAN);

    let text = text(&output);
    assert!(output.status.success(), "the commit failed:\n{text}");
    assert!(
        text.contains(PASSED),
        "the hook didn't report its checks:\n{text}"
    );
    assert!(
        text.contains(STAND_IN),
        "the hook didn't run the content rules:\n{text}"
    );
    assert_ne!(clone.head(), before);
    let committed = clone.git_ok(["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(committed, "crates/azure-double/tests/length.rs\n");
}

#[test]
fn hook_stops_when_the_content_rules_fail() {
    let clone = ScratchClone::new("content");
    let before = clone.head();

    let output = clone.commit(FAIL_CONTENT, "");

    let text = text(&output);
    assert!(!output.status.success(), "the commit succeeded:\n{text}");
    assert!(text.contains(STAND_IN), "{text}");
    assert!(!text.contains(PASSED), "{text}");
    assert_eq!(clone.head(), before);
}

#[test]
fn hook_never_stops_a_commit_for_the_screenshots() {
    let clone = ScratchClone::new("screenshots");
    let before = clone.head();

    let output = clone.commit("screenshots-fail", "");

    let text = text(&output);
    assert!(output.status.success(), "the commit failed:\n{text}");
    assert!(text.contains("stand-in xtask: screenshots --hook"), "{text}");
    assert_ne!(clone.head(), before);
}

#[test]
fn hook_checks_staged_content() {
    let clone = ScratchClone::new("staged");
    let path = "crates/azure-double/tests/length.rs";

    // A lock in the index fails even when the working tree no longer has it.
    let before = clone.head();
    clone.write(path, LOCKED);
    clone.git_ok(["add", path]);
    clone.write(path, CLEAN);
    let output = clone.commit_staged();
    let rejected = text(&output);
    assert!(
        !output.status.success(),
        "a staged lock was committed:\n{rejected}"
    );
    assert!(rejected.contains("disallowed_types"), "{rejected}");
    assert_eq!(clone.head(), before);

    // A clean index passes even when the working tree adds a lock.
    clone.write(path, CLEAN);
    clone.git_ok(["add", path]);
    clone.write(path, LOCKED);
    let output = clone.commit_staged();
    let accepted = text(&output);
    assert!(output.status.success(), "the commit failed:\n{accepted}");
    assert_ne!(clone.head(), before);
    let committed = clone.git_ok(["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(committed, format!("{path}\n"));
    assert_eq!(clone.git_ok(["show", &format!("HEAD:{path}")]), CLEAN);
    assert_eq!(clone.read(path), LOCKED);

    // An unstaged toolchain file that no toolchain matches changes nothing.
    // Without RUSTUP_TOOLCHAIN, which `cargo test` sets, rustup reads the file.
    let staged = clone.head();
    let other = "crates/azure-double/tests/other.rs";
    clone.write("rust-toolchain.toml", "[toolchain]\nchannel = \"0.0.0\"\n");
    clone.write(other, CLEAN);
    clone.git_ok(["add", other]);
    let output = clone
        .commit_command()
        .env_remove("RUSTUP_TOOLCHAIN")
        .output()
        .expect("git commit starts");
    let accepted = text(&output);
    assert!(output.status.success(), "the commit failed:\n{accepted}");
    assert!(accepted.contains(STAND_IN), "{accepted}");
    assert_ne!(clone.head(), staged);
}

/// With `CARGO_BUILD_TARGET` set, even to the host, Cargo puts the task under a
/// directory named for the target. The hook runs the task that Cargo reports,
/// not an older one in `target/pre-commit/debug`.
#[cfg(unix)]
#[test]
fn hook_runs_the_task_it_builds_for_a_configured_target() {
    let clone = ScratchClone::new("build-target");
    let rustc = Command::new("rustc")
        .arg("-vV")
        .current_dir(&clone.dir)
        .output()
        .expect("rustc starts");
    assert!(rustc.status.success(), "{}", text(&rustc));
    let host = String::from_utf8(rustc.stdout)
        .expect("rustc prints UTF-8")
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .expect("rustc names its host");
    let stale = clone.dir.join("target/pre-commit/debug/xtask");
    fs::create_dir_all(stale.parent().expect("the task has a directory"))
        .expect("the build directory is created");
    executable::write_executable(&stale, "#!/bin/sh\necho 'stale xtask' >&2\nexit 1\n");
    let before = clone.head();
    clone.write("crates/azure-double/tests/length.rs", CLEAN);
    clone.git_ok(["add", "crates/azure-double/tests/length.rs"]);

    let output = clone
        .commit_command()
        .env("CARGO_BUILD_TARGET", &host)
        .output()
        .expect("git commit starts");

    let text = text(&output);
    assert!(output.status.success(), "the commit failed:\n{text}");
    assert!(text.contains(STAND_IN), "{text}");
    assert!(!text.contains("stale xtask"), "{text}");
    assert_ne!(clone.head(), before);
}

/// The copy of the index keeps an unchanged file's modification time, so Cargo doesn't rebuild
/// for it, and drops a file that the commit removes.
#[test]
fn hook_updates_only_the_changed_files_of_its_copy() {
    let clone = ScratchClone::new("copy");
    let path = "crates/azure-double/tests/length.rs";
    let output = clone.commit(path, CLEAN);
    assert!(output.status.success(), "{}", text(&output));
    let copied = clone
        .dir
        .join("target/pre-commit/staged")
        .join(MEMBER)
        .join("src/lib.rs");
    let modified = || {
        fs::metadata(&copied)
            .and_then(|metadata| metadata.modified())
            .expect("the copy has a modification time")
    };
    let first = modified();

    let output = clone.commit("notes.txt", "A note.\n");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(modified(), first);

    // A removed file leaves the copy too, so a module that still names it fails.
    let lib = format!("{MEMBER}/src/lib.rs");
    let module = format!("{MEMBER}/src/part.rs");
    clone.write(&module, "//! A part.\n");
    clone.git_ok(["add", &module]);
    let output = clone.commit(&lib, "//! A crate to commit into.\n\nmod part;\n");
    assert!(output.status.success(), "{}", text(&output));
    let before = clone.head();
    clone.git_ok(["rm", "--quiet", &module]);

    let output = clone.commit_staged();

    let rejected = text(&output);
    assert!(
        !output.status.success(),
        "the commit succeeded:\n{rejected}"
    );
    assert!(rejected.contains("part"), "{rejected}");
    assert_eq!(clone.head(), before);
}

/// A file that something changed, deleted or added in the copy doesn't reach the checks.
#[test]
fn hook_restores_its_copy() {
    let clone = ScratchClone::new("restore");
    let output = clone.commit("crates/azure-double/tests/length.rs", CLEAN);
    assert!(output.status.success(), "{}", text(&output));
    let copy = clone.dir.join("target/pre-commit/staged").join(MEMBER);
    let lib = copy.join("src/lib.rs");
    let kept = fs::read_to_string(&lib).expect("the copy is readable");
    let deleted = copy.join("tests/length.rs");
    let planted = copy.join("tests/planted.rs");

    fs::write(&lib, "not Rust").expect("the copy is changed");
    fs::remove_file(&deleted).expect("the copy is deleted");
    fs::write(&planted, "not Rust").expect("a file is planted");
    // Removing files from the copy leaves the working tree's untracked files alone.
    clone.write("untracked.txt", "Mine.\n");

    let output = clone.commit("notes.txt", "A note.\n");

    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(fs::read_to_string(&lib).expect("restored"), kept);
    assert_eq!(fs::read_to_string(&deleted).expect("restored"), CLEAN);
    assert!(!planted.exists(), "the planted file stayed");
    assert_eq!(
        clone.git_ok(["status", "--porcelain"]),
        "?? untracked.txt\n"
    );
}

/// Names the entries in `dir`, or none when it doesn't exist.
fn entries(dir: &Path) -> Vec<String> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .map(|entry| {
            entry
                .expect("the directory entry is readable")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn hook_isolated_per_worktree() {
    let first = ScratchClone::new("isolated-first");
    let second = ScratchClone::new("isolated-second");
    let path = "crates/azure-double/tests/length.rs";
    let shared = temp_dir().join(format!("commit-hook-shared-{}", process::id()));
    let _ = fs::remove_dir_all(&shared);

    let before = second.head();
    second.write(path, CLEAN);
    second.git_ok(["add", path]);
    let clean = second.commit_with_target_dir(&shared);
    assert!(
        clean.status.success(),
        "the commit failed:\n{}",
        text(&clean)
    );
    assert_ne!(second.head(), before);
    assert_eq!(second.git_ok(["show", &format!("HEAD:{path}")]), CLEAN);

    let before = first.head();
    first.write(path, LOCKED);
    first.git_ok(["add", path]);
    let locked = first.commit_with_target_dir(&shared);
    let rejected = text(&locked);
    assert!(
        !locked.status.success(),
        "a staged lock was committed:\n{rejected}"
    );
    assert!(rejected.contains("disallowed_types"), "{rejected}");
    assert_eq!(first.head(), before);

    let shared_entries = entries(&shared);
    let _ = fs::remove_dir_all(&shared);
    assert_eq!(
        shared_entries,
        Vec::<String>::new(),
        "the hook wrote build output to the shared CARGO_TARGET_DIR"
    );
    for clone in [&first, &second] {
        assert_eq!(clone.build_dirs(), ["pre-commit"]);
    }
}
