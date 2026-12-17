//! Tests for `cargo xtask lint-content` and `cargo xtask lint --staged`, which
//! check the content of the repository that contains the current directory.
//!
//! Each test runs the task in its own small repository inside the test run's
//! temporary directory. Git reads no global or system configuration there and
//! runs no hook, so the contributor's own Git setup doesn't change the result.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const ENTRY: &str = "- Add help. ([#41](https://github.com/Azure/double/pull/41) by [@sample-user](https://github.com/sample-user))";

/// A small repository, removed when dropped.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("lint-content-{name}-{}", process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("a stale scratch repository is removed");
        }
        fs::create_dir_all(&dir).expect("the scratch repository is created");
        let scratch = Self { dir };
        scratch.git(["init", "--quiet", "--template="]);
        for (key, value) in [
            ("user.name", "dev"),
            ("user.email", "dev@example.com"),
            ("commit.gpgsign", "false"),
            ("core.hooksPath", "no-hooks"),
            ("core.attributesFile", "/dev/null"),
        ] {
            scratch.git(["config", "--local", key, value]);
        }
        scratch
    }

    fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE");
        command
    }

    fn git<const N: usize>(&self, args: [&str; N]) {
        let output = self.command("git").args(args).output().expect("git starts");
        assert!(output.status.success(), "git {args:?}:\n{}", text(&output));
    }

    fn write(&self, path: &str, contents: &str) {
        fs::write(self.dir.join(path), contents).expect("the file is written");
    }

    fn stage(&self, path: &str, contents: &str) {
        self.write(path, contents);
        self.git(["add", path]);
    }

    fn xtask(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_xtask"))
            .args(args)
            .output()
            .expect("xtask starts")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn changelog(entry: &str) -> String {
    format!("# Changelog\n\n## [Unreleased]\n\n### Added\n\n{entry}\n")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_staged_placeholder_warns_and_a_committed_one_fails() {
    let scratch = Scratch::new("placeholder");
    scratch.stage("CHANGELOG.md", &changelog(&ENTRY.replace("41", "9907")));
    let warning = "warning: CHANGELOG.md:7: The pull request link [#9907](https://github.com/Azure/double/pull/9907) uses a placeholder number.";

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(0), "{output}");
    assert!(output.contains(warning), "{output}");
    assert!(
        output.contains("The staged files pass the content rules, with 1 warning."),
        "{output}"
    );

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&warning.replace("warning:", "error:")),
        "{output}"
    );
    assert!(
        output.contains("The tracked files break the content rules in 1 place."),
        "{output}"
    );
}

#[test]
fn staged_mode_reads_the_index_and_the_full_check_the_working_tree() {
    let scratch = Scratch::new("staged");
    let mismatched = changelog(&ENTRY.replace("[#41]", "[#42]"));
    scratch.stage("CHANGELOG.md", &mismatched);
    scratch.write("CHANGELOG.md", &changelog(ENTRY));

    let rejected = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&rejected);
    assert_eq!(rejected.status.code(), Some(1), "{output}");
    assert!(
        output.contains("error: CHANGELOG.md:7: The pull request link's text #42 differs from its URL's number 41."),
        "{output}"
    );
    assert_eq!(tree.status.code(), Some(0), "{}", text(&tree));

    scratch.stage("CHANGELOG.md", &changelog(ENTRY));
    scratch.write("CHANGELOG.md", &mismatched);

    let accepted = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&accepted);
    assert_eq!(accepted.status.code(), Some(0), "{output}");
    assert!(
        output.contains("The staged files pass the content rules, with 0 warnings."),
        "{output}"
    );
    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(
        output.contains("error: CHANGELOG.md:7: The pull request link's text #42 differs from its URL's number 41."),
        "{output}"
    );
}

#[test]
fn staged_mode_checks_only_staged_files() {
    let scratch = Scratch::new("unstaged");
    scratch.stage("CHANGELOG.md", &changelog(&ENTRY.replace("[#41]", "[#42]")));
    scratch.git(["commit", "--quiet", "--message", "Start"]);
    scratch.stage("README.md", "# Readme\n");

    let staged = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));
    assert_eq!(tree.status.code(), Some(1), "{}", text(&tree));
}

#[test]
fn the_full_check_fails_without_a_changelog() {
    let scratch = Scratch::new("missing");
    let missing = "error: CHANGELOG.md: The file is missing. Restore it.";
    scratch.stage("README.md", "# Readme\n");

    let untracked = scratch.xtask(&["lint-content"]);
    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&untracked);
    assert_eq!(untracked.status.code(), Some(1), "{output}");
    assert!(output.contains(missing), "{output}");
    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));

    scratch.stage("CHANGELOG.md", &changelog(ENTRY));
    fs::remove_file(scratch.dir.join("CHANGELOG.md")).expect("the changelog is removed");

    let deleted = scratch.xtask(&["lint-content"]);

    let output = text(&deleted);
    assert_eq!(deleted.status.code(), Some(1), "{output}");
    assert!(output.contains(missing), "{output}");
}

/// Git paths are bytes. An index entry whose name isn't UTF-8, which Linux
/// allows, leaves the changelog check unchanged. The entry has no file, so the
/// test also runs on file systems that refuse such names.
#[cfg(unix)]
#[test]
fn a_path_that_isnt_utf8_leaves_the_changelog_check_unchanged() {
    use std::io::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::process::Stdio;

    let scratch = Scratch::new("bytes");
    scratch.stage("CHANGELOG.md", &changelog(ENTRY));
    let mut hash = scratch
        .command("git")
        .args(["hash-object", "-w", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("git starts");
    hash.stdin
        .take()
        .expect("git reads standard input")
        .write_all(b"notes\n")
        .expect("the blob is written");
    let blob = hash.wait_with_output().expect("git ends");
    assert!(blob.status.success(), "{}", text(&blob));
    let blob = String::from_utf8(blob.stdout).expect("the hash is ASCII");
    let name = OsStr::from_bytes(b"notes-\xff.txt");
    let mut cacheinfo = std::ffi::OsString::from(format!("100644,{},", blob.trim()));
    cacheinfo.push(name);
    let added = scratch
        .command("git")
        .args([
            OsStr::new("update-index"),
            OsStr::new("--add"),
            OsStr::new("--cacheinfo"),
        ])
        .arg(&cacheinfo)
        .output()
        .expect("git starts");
    assert!(added.status.success(), "{}", text(&added));

    let staged = scratch.xtask(&["lint", "--staged"]);
    scratch.git(["commit", "--quiet", "--message", "Start"]);
    let tree = scratch.xtask(&["lint-content"]);

    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));
    assert_eq!(tree.status.code(), Some(0), "{}", text(&tree));
}

#[test]
fn content_rejects_unknown_arguments() {
    let scratch = Scratch::new("arguments");

    for args in [
        &["lint-content", "--all"][..],
        &["lint-content", "--staged", "extra"],
        &["lint", "--staged", "extra"],
    ] {
        let output = scratch.xtask(args);

        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(
            text(&output).contains("Usage: cargo xtask lint"),
            "{}",
            text(&output)
        );
    }
}

#[test]
fn a_text_file_without_a_final_newline_fails_unless_exempt() {
    let scratch = Scratch::new("newline");
    scratch.stage(
        ".editorconfig",
        "root = true\n\n[*]\ninsert_final_newline = true\n\n[*.snap]\ninsert_final_newline = false\n",
    );
    scratch.stage(
        ".gitattributes",
        "*.lock linguist-generated\n*.bin -text\ncopies/** -whitespace\n",
    );
    for path in ["output.snap", "packages.lock", "image.bin"] {
        scratch.stage(path, "no newline");
    }
    fs::create_dir_all(scratch.dir.join("copies")).expect("the directory is created");
    scratch.stage("copies/advisory.md", "no newline");
    scratch.stage("notes.md", "first\nsecond");

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains("error: notes.md:2: The file doesn't end with a newline, which .editorconfig requires. Add one after the last line."),
        "{output}"
    );
    assert!(
        output.contains("The staged files break the content rules in 1 place."),
        "{output}"
    );

    scratch.stage("notes.md", "first\nsecond\n");

    let fixed = scratch.xtask(&["lint", "--staged"]);

    assert_eq!(fixed.status.code(), Some(0), "{}", text(&fixed));

    // Unstaged edits to both files change only the full check, which reads
    // the working tree's copies.
    scratch.write(
        ".editorconfig",
        "root = true\n\n[*]\ninsert_final_newline = true\n",
    );
    scratch.write(".gitattributes", "*.bin -text\ncopies/** -whitespace\n");

    let staged = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));
    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for path in ["output.snap", "packages.lock"] {
        assert!(output.contains(&format!("error: {path}:1:")), "{output}");
    }
}

/// A committed file breaks the rule in the full check, which CI runs, but not in
/// the staged check of a commit that leaves the file unchanged.
#[test]
fn the_full_check_reports_a_committed_file_that_the_staged_check_skips() {
    let scratch = Scratch::new("committed");
    let finding = "error: notes.md:2: The file doesn't end with a newline, which .editorconfig requires. Add one after the last line.";
    scratch.stage(
        ".editorconfig",
        "root = true\n\n[*]\ninsert_final_newline = true\n",
    );
    scratch.stage("CHANGELOG.md", &changelog(ENTRY));
    scratch.stage("notes.md", "first\nsecond");
    scratch.git(["commit", "--quiet", "--message", "Start"]);
    scratch.stage("README.md", "# Readme\n");

    let tree = scratch.xtask(&["lint-content"]);
    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(output.contains(finding), "{output}");
    assert!(
        output.contains("The tracked files break the content rules in 1 place."),
        "{output}"
    );
    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));

    scratch.stage("notes.md", "first\nsecond\n");

    let fixed = scratch.xtask(&["lint-content"]);

    let output = text(&fixed);
    assert_eq!(fixed.status.code(), Some(0), "{output}");
    assert!(!output.contains("notes.md"), "{output}");
}

#[test]
fn without_an_editorconfig_no_final_newline_is_required() {
    let scratch = Scratch::new("no-editorconfig");
    scratch.stage("notes.md", "no newline");

    let staged = scratch.xtask(&["lint", "--staged"]);

    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));
}

#[cfg(unix)]
#[test]
fn the_rules_skip_symbolic_links() {
    let scratch = Scratch::new("symlink");
    scratch.stage(
        ".editorconfig",
        "root = true\n\n[*]\ninsert_final_newline = true\n",
    );
    scratch.stage("CHANGELOG.md", &changelog(ENTRY));
    // Neither the link's staged text nor its untracked target ends with a
    // newline, so reading either one would fail.
    scratch.write("target.md", "no newline");
    std::os::unix::fs::symlink("target.md", scratch.dir.join("link.md"))
        .expect("the link is created");
    scratch.git(["add", "link.md"]);

    let staged = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));
    assert_eq!(tree.status.code(), Some(0), "{}", text(&tree));

    // A committed link that becomes a regular file is checked when staged.
    scratch.git(["commit", "--quiet", "--message", "Add the link"]);
    fs::remove_file(scratch.dir.join("link.md")).expect("the link is removed");
    scratch.stage("link.md", "no newline");

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(output.contains("error: link.md:1:"), "{output}");
}

#[test]
fn the_rules_skip_submodules() {
    let scratch = Scratch::new("submodule");
    scratch.stage(
        ".editorconfig",
        "root = true\n\n[*]\ninsert_final_newline = true\n",
    );
    scratch.stage("CHANGELOG.md", &changelog(ENTRY));
    fs::create_dir_all(scratch.dir.join("sub")).expect("the directory is created");
    scratch.git([
        "update-index",
        "--add",
        "--cacheinfo",
        "160000,1111111111111111111111111111111111111111,sub",
    ]);

    let staged = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));
    assert_eq!(tree.status.code(), Some(0), "{}", text(&tree));
}

#[test]
fn a_staged_file_git_cannot_read_is_an_error() {
    let scratch = Scratch::new("unreadable");
    scratch.git([
        "update-index",
        "--add",
        "--cacheinfo",
        "100644,1111111111111111111111111111111111111111,CHANGELOG.md",
    ]);

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains("git cat-file blob :CHANGELOG.md failed"),
        "{output}"
    );
}

#[test]
fn documentation_wording_is_checked_only_in_documentation() {
    let scratch = Scratch::new("wording");
    fs::create_dir_all(scratch.dir.join("docs")).expect("the directory is created");
    fs::create_dir_all(scratch.dir.join("notes")).expect("the directory is created");
    scratch.stage("docs/page.md", "The task doesn't run yet.\n");
    scratch.stage("notes/page.md", "The task doesn't run yet.\n");

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains("error: docs/page.md:1: \"yet\" dates the statement."),
        "{output}"
    );
    assert!(!output.contains("notes/page.md"), "{output}");

    scratch.stage("docs/page.md", "The task doesn't run.\n");

    let fixed = scratch.xtask(&["lint", "--staged"]);

    assert_eq!(fixed.status.code(), Some(0), "{}", text(&fixed));
}
