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

#[path = "support/link.rs"]
mod link;

#[path = "support/unpinned.rs"]
mod unpinned;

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
        let file = self.dir.join(path);
        let folder = file.parent().expect("the file is in a folder");
        fs::create_dir_all(folder).expect("the folder is made");
        fs::write(file, contents).expect("the file is written");
    }

    fn stage(&self, path: &str, contents: &str) {
        self.write(path, contents);
        self.git(["add", path]);
    }

    /// Copies the sources of this repository's generated pages that aren't in the task itself, so
    /// that `cargo xtask pages` can write every page.
    fn with_page_sources(&self) {
        for source in [
            "tests/acceptance/client-endpoints/cases.json",
            "crates/azure-double/src/cli/cloud/options.json",
            "docs/clients/clients.yaml",
            "docs/services/services.yaml",
            "tests/acceptance/arm/suite.toml",
            "tests/acceptance/arm/azure-cli-sign-in.sh",
        ] {
            let text = fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join(source),
            )
            .expect("the source is readable");
            if source == "docs/services/services.yaml" {
                self.write(source, &unpinned::without_pins(&text));
            } else {
                self.write(source, &text);
            }
        }
        // The sample and the client table each need a page with its markers.
        self.write(
            "docs/clients/azure-cli.md",
            "# Azure CLI\n\n<!-- sample:start -->\n<!-- sample:end -->\n",
        );
        self.write(
            "docs/services/arm/connect.md",
            "# Connect a client\n\n<!-- clients:start -->\n<!-- clients:end -->\n",
        );
        // The crate table needs a workspace and a page with its markers.
        self.write("Cargo.toml", "[workspace]\nmembers = []\n");
        self.write(
            "docs/architecture.md",
            "# Architecture\n\n<!-- crates:start -->\n<!-- crates:end -->\n",
        );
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

/// An `.editorconfig` that requires a final newline in every file.
const EDITORCONFIG: &str = "root = true\n\n[*]\ninsert_final_newline = true\n";

/// What the task reports for `notes.md` when its second line has no newline.
const NOTES_FINDING: &str = "error: notes.md:2: The file doesn't end with a newline, which .editorconfig requires. Add one after the last line.";

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn staged_mode_reads_the_index_and_the_full_check_the_working_tree() {
    let scratch = Scratch::new("staged");
    scratch.stage(".editorconfig", EDITORCONFIG);
    scratch.stage("notes.md", "first\nsecond");
    scratch.write("notes.md", "first\nsecond\n");

    let rejected = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&rejected);
    assert_eq!(rejected.status.code(), Some(1), "{output}");
    assert!(output.contains(NOTES_FINDING), "{output}");
    assert_eq!(tree.status.code(), Some(0), "{}", text(&tree));

    scratch.stage("notes.md", "first\nsecond\n");
    scratch.write("notes.md", "first\nsecond");

    let accepted = scratch.xtask(&["lint", "--staged"]);
    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&accepted);
    assert_eq!(accepted.status.code(), Some(0), "{output}");
    assert!(
        output.contains("The staged files pass the content rules."),
        "{output}"
    );
    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(output.contains(NOTES_FINDING), "{output}");
}

/// Git paths are bytes. The rules skip an index entry whose name isn't UTF-8,
/// which Linux allows, and still check the other files. The entry has no file,
/// so the test also runs on file systems that refuse such names.
#[cfg(unix)]
#[test]
fn the_rules_skip_a_path_that_isnt_utf8_and_check_the_rest() {
    use std::io::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::process::Stdio;

    let scratch = Scratch::new("bytes");
    scratch.stage(".editorconfig", EDITORCONFIG);
    scratch.stage("notes.md", "first\nsecond");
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
        .write_all(b"no newline")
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

    for (output, files) in [(staged, "staged"), (tree, "tracked")] {
        let printed = text(&output);
        assert_eq!(output.status.code(), Some(1), "{printed}");
        assert!(printed.contains(NOTES_FINDING), "{printed}");
        assert!(
            printed.contains(&format!(
                "The {files} files break the content rules in 1 place."
            )),
            "{printed}"
        );
    }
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
    scratch.stage(".editorconfig", EDITORCONFIG);
    scratch.stage("notes.md", "first\nsecond");
    scratch.git(["commit", "--quiet", "--message", "Start"]);
    scratch.stage("README.md", "# Readme\n");

    let tree = scratch.xtask(&["lint-content"]);
    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(output.contains(NOTES_FINDING), "{output}");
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
fn a_page_that_links_to_a_pull_request_fails_and_a_generated_block_or_an_issue_link_passes() {
    let scratch = Scratch::new("pull-links");
    scratch.with_page_sources();
    let link = "Fixed in [#12](https://github.com/Azure/double/pull/12).\n";
    scratch.stage(
        "docs/guide.md",
        &format!(
            "# Guide\n\n<!-- coverage-matrix:start -->\n{link}<!-- coverage-matrix:end -->\n\nTracked in [#13](https://github.com/Azure/double/issues/13).\n"
        ),
    );

    let clean = scratch.xtask(&["lint-content"]);

    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean));

    scratch.stage("docs/CHANGELOG.md", &format!("# Changelog\n\n{link}"));
    scratch.stage(
        "docs/release-notes.md",
        &format!("# Release notes\n\n{link}"),
    );

    let exempt = scratch.xtask(&["lint-content"]);

    assert_eq!(exempt.status.code(), Some(0), "{}", text(&exempt));

    scratch.stage("docs/notes.md", &format!("# Notes\n\n{link}"));

    let found = scratch.xtask(&["lint-content"]);

    let output = text(&found);
    assert_eq!(found.status.code(), Some(1), "{output}");
    assert!(
        output.contains("docs/notes.md:3: This line links to a pull request of this repository."),
        "{output}"
    );
    assert!(!output.contains("CHANGELOG.md"), "{output}");
    assert!(!output.contains("release-notes.md"), "{output}");
    assert!(!output.contains("docs/guide.md"), "{output}");
}

#[test]
fn an_opening_marker_without_its_end_fails_and_a_pull_request_link_after_it_still_fails() {
    let scratch = Scratch::new("pull-links-unmatched");
    scratch.with_page_sources();
    scratch.stage(
        "docs/guide.md",
        "# Guide\n\n<!-- coverage-matrix:start -->\n| Case |\n<!-- coverage-matrix:edn -->\n\nFixed in [#12](https://github.com/Azure/double/pull/12).\n",
    );

    let found = scratch.xtask(&["lint-content"]);

    let output = text(&found);
    assert_eq!(found.status.code(), Some(1), "{output}");
    assert!(
        output.contains(
            "docs/guide.md:3: This generated block has no `<!-- coverage-matrix:end -->` line"
        ),
        "{output}"
    );
    assert!(
        output.contains("docs/guide.md:7: This line links to a pull request of this repository."),
        "{output}"
    );
}

#[test]
fn an_opening_marker_without_its_end_does_not_take_the_next_block_s_end() {
    let scratch = Scratch::new("pull-links-borrowed-end");
    scratch.with_page_sources();
    scratch.stage(
        "docs/guide.md",
        "# Guide\n\n<!-- coverage-matrix:start -->\n| Case |\n\nFixed in [#12](https://github.com/Azure/double/pull/12).\n\n<!-- coverage-matrix:start -->\n| Case |\n<!-- coverage-matrix:end -->\n",
    );

    let found = scratch.xtask(&["lint-content"]);

    let output = text(&found);
    assert_eq!(found.status.code(), Some(1), "{output}");
    assert!(
        output.contains(
            "docs/guide.md:3: This generated block has no `<!-- coverage-matrix:end -->` line"
        ),
        "{output}"
    );
    assert!(
        output.contains("docs/guide.md:6: This line links to a pull request of this repository."),
        "{output}"
    );
}

#[test]
fn a_relative_pull_request_link_fails_and_code_or_another_host_passes() {
    let scratch = Scratch::new("pull-links-markdown");
    scratch.with_page_sources();
    scratch.stage(
        "docs/guide.md",
        "# Guide\n\nRun `gh pr view /pull/123`.\n\nRead [the data](https://example.com/pull/123.json).\n\nSee [PR](pull/123).\n\nSee <https://GITHUB.COM/Azure/double/pull/123>.\n\nSeen\u{a0}https://GITHUB.COM/Azure/double/pull/124 earlier.\n\n.NET 11 does ([dotnet/runtime#123076](https://github.com/dotnet/runtime/pull/123076)).\n",
    );

    let found = scratch.xtask(&["lint-content"]);

    let output = text(&found);
    assert_eq!(found.status.code(), Some(1), "{output}");
    assert!(
        output.contains("docs/guide.md:7: This line links to a pull request of this repository."),
        "{output}"
    );
    assert!(
        output.contains("docs/guide.md:9: This line links to a pull request of this repository."),
        "{output}"
    );
    assert!(
        output.contains("docs/guide.md:11: This line links to a pull request of this repository."),
        "{output}"
    );
    assert!(!output.contains("docs/guide.md:3:"), "{output}");
    assert!(!output.contains("docs/guide.md:5:"), "{output}");
    assert!(!output.contains("docs/guide.md:13:"), "{output}");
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
    scratch.stage(".editorconfig", EDITORCONFIG);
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
    scratch.stage(".editorconfig", EDITORCONFIG);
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
    scratch.stage(".editorconfig", EDITORCONFIG);
    scratch.git([
        "update-index",
        "--add",
        "--cacheinfo",
        "100644,1111111111111111111111111111111111111111,notes.md",
    ]);

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains("git cat-file blob :notes.md failed"),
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

#[test]
fn an_unlisted_script_fails_by_extension_or_shebang_line() {
    let scratch = Scratch::new("scripts");
    scratch.stage("tool.ps1", "Write-Output 'tool'\n");
    scratch.stage("tool", "#!/bin/sh\necho tool\n");
    scratch.stage("client.py", "#!/usr/bin/env python3\n");
    scratch.stage("notes", "plain text\n");
    for args in [&["lint-content", "--staged"][..], &["lint-content"][..]] {
        let output = scratch.xtask(args);
        let out = text(&output);
        assert!(!output.status.success(), "{args:?}:\n{out}");
        assert!(
            out.contains("error: tool.ps1:1: The file is a script."),
            "{out}"
        );
        assert!(
            out.contains("error: tool:1: The file is a script."),
            "{out}"
        );
        assert!(!out.contains("client.py"), "{out}");
        assert!(!out.contains("notes"), "{out}");
    }

    // Each check reads the first line from its own copy: the staged check from
    // the index, the full check from the working tree.
    scratch.write("tool", "plain text\n");
    scratch.write("notes", "#!/bin/sh\n");
    let staged = text(&scratch.xtask(&["lint-content", "--staged"]));
    let tree = text(&scratch.xtask(&["lint-content"]));
    assert!(
        staged.contains("error: tool:1: The file is a script."),
        "{staged}"
    );
    assert!(!staged.contains("notes"), "{staged}");
    assert!(!tree.contains("error: tool:1:"), "{tree}");
    assert!(
        tree.contains("error: notes:1: The file is a script."),
        "{tree}"
    );
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_named_like_a_script_fails() {
    let scratch = Scratch::new("script-link");
    // The final newline rule covers every file, so the link reaches the read
    // that skips symbolic links.
    scratch.stage(".editorconfig", EDITORCONFIG);
    scratch.write("target.txt", "text\n");
    std::os::unix::fs::symlink("target.txt", scratch.dir.join("link.sh"))
        .expect("the link is created");
    scratch.git(["add", "link.sh"]);
    for args in [&["lint-content", "--staged"][..], &["lint-content"][..]] {
        let output = scratch.xtask(args);
        let out = text(&output);
        assert!(
            out.contains("error: link.sh:1: The file is a script."),
            "{args:?}:\n{out}"
        );
    }
}

#[test]
fn the_full_check_reports_a_listed_script_that_git_does_not_track() {
    let scratch = Scratch::new("script-list");
    fs::create_dir_all(scratch.dir.join("xtask/src/content"))
        .expect("the list's folder is created");
    scratch.stage("xtask/src/content/scripts.rs", "// The list's file.\n");
    let output = scratch.xtask(&["lint-content"]);
    let out = text(&output);
    assert!(!output.status.success(), "{out}");
    assert!(
        out.contains("error: xtask/src/content/scripts.rs:1: The script list names xtask/ci/prepare.sh, which Git doesn't track."),
        "{out}"
    );
    // The staged check sees only the staged files, so it can't tell.
    let staged = scratch.xtask(&["lint-content", "--staged"]);
    assert!(
        !text(&staged).contains("The script list names"),
        "{}",
        text(&staged)
    );
}

#[test]
fn a_table_cell_over_the_limit_fails_both_checks() {
    let scratch = Scratch::new("long-cell");
    let cell = "a".repeat(81);
    scratch.stage(
        "docs/services/notes.md",
        &format!("| A |\n|---|\n| {cell} |\n"),
    );

    for args in [&["lint-content"][..], &["lint-content", "--staged"]] {
        let output = scratch.xtask(args);
        let out = text(&output);
        assert!(!output.status.success(), "{out}");
        assert!(
            out.contains(
                "error: docs/services/notes.md:3: The table cell shows 81 characters, over the limit of 80."
            ),
            "{out}"
        );
    }
}

#[test]
fn a_long_cell_beside_the_operations_of_the_arm_page_fails_both_checks() {
    let scratch = Scratch::new("long-cell-arm");
    let long = "a".repeat(81);
    scratch.stage(
        "docs/services/arm/README.md",
        &format!(
            "<!-- operations:start -->\n| A |\n|---|\n| {long} |\n<!-- operations:end -->\n\n| A |\n|---|\n| {long} |\n"
        ),
    );

    for args in [&["lint-content"][..], &["lint-content", "--staged"]] {
        let output = scratch.xtask(args);
        let out = text(&output);
        assert!(!output.status.success(), "{out}");
        assert!(
            out.contains(
                "error: docs/services/arm/README.md:9: The table cell shows 81 characters, over the limit of 80."
            ),
            "{out}"
        );
        assert!(!out.contains("README.md:4: "), "{out}");
    }
}

#[test]
fn the_full_check_reports_a_generated_page_that_differs_from_its_sources() {
    let scratch = Scratch::new("generated-page");
    let cases = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/acceptance/client-endpoints/cases.json"),
    )
    .expect("cases.json is readable");
    scratch.stage("tests/acceptance/client-endpoints/cases.json", &cases);
    // The cases hold settings that the authority rule reports in a repository without its list.
    // Committing them leaves only the page staged.
    scratch.git(["commit", "--quiet", "--message", "Add the sources"]);
    scratch.stage("docs/client-endpoints.md", "# Client endpoint probes\n");
    let output = scratch.xtask(&["lint-content"]);
    let out = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(
        out.contains("error: docs/client-endpoints.md:1: The page differs from what its sources give. Run `cargo xtask pages` and commit the result."),
        "{out}"
    );
    // The staged check doesn't see every source, so it leaves the page out.
    let staged = scratch.xtask(&["lint-content", "--staged"]);
    assert!(staged.status.success(), "{}", text(&staged));

    // A page whose sources are gone can't be generated, which the check reports with the reason.
    scratch.git([
        "rm",
        "-f",
        "--quiet",
        "tests/acceptance/client-endpoints/cases.json",
    ]);
    let output = scratch.xtask(&["lint-content"]);
    let out = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(
        out.contains(
            "error: docs/client-endpoints.md:1: The page can't be generated from its sources: "
        ),
        "{out}"
    );
}

#[test]
fn documentation_fails_on_an_avoided_word_or_an_em_dash() {
    let scratch = Scratch::new("avoided");
    scratch.stage(
        "README.md",
        "The list is the source of truth.\nThe task runs \u{2014} then stops.\n",
    );

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains(
            "error: README.md:1: \"truth\" is a word that the documentation instructions avoid."
        ),
        "{output}"
    );
    assert!(
        output.contains("error: README.md:2: The line has an em dash outside a quotation."),
        "{output}"
    );
}

#[test]
fn the_full_check_reports_a_link_to_a_missing_file_or_heading() {
    let scratch = Scratch::new("links");
    fs::create_dir_all(scratch.dir.join("docs")).expect("the directory is created");
    scratch.stage("docs/guide.md", "# Guide\n\n## Set up\n");
    scratch.stage(
        "docs/page.md",
        "# Page\n\nRead [the guide](guide.md#set-up) and [the code](../src).\n\nThen read [the rest](gone.md) and [the end](guide.md#the-end).\n",
    );
    // A file that Git doesn't track is missing for a reader of the repository.
    scratch.write("docs/gone.md", "# Gone\n");

    let output = scratch.xtask(&["lint-content"]);

    let out = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    for finding in [
        "error: docs/page.md:3: The link target ../src names src, which Git doesn't track. Link to a tracked file or folder.",
        "error: docs/page.md:5: The link target gone.md names docs/gone.md, which Git doesn't track. Link to a tracked file or folder.",
        "error: docs/page.md:5: The link target guide.md#the-end names the heading #the-end, which docs/guide.md doesn't have. Use the fragment of a heading in that file.",
        "The tracked files break the content rules in 3 places.",
    ] {
        assert!(out.contains(finding), "{finding}\n{out}");
    }
    // The staged check sees only the staged files, so it reads no link.
    let staged = scratch.xtask(&["lint-content", "--staged"]);
    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));

    fs::create_dir_all(scratch.dir.join("src")).expect("the directory is created");
    scratch.stage("src/lib.rs", "//! The code.\n");
    scratch.stage("docs/gone.md", "# Gone\n");
    scratch.stage("docs/guide.md", "# Guide\n\n## Set up\n\n## The end\n");

    let fixed = scratch.xtask(&["lint-content"]);

    assert_eq!(fixed.status.code(), Some(0), "{}", text(&fixed));
}

#[test]
fn a_pinned_source_label_that_differs_from_its_link_fails() {
    let scratch = Scratch::new("pins");
    // The link is built here so that this file holds no label that differs
    // from its link.
    let comment = |label: &str| {
        format!(
            "//! The operation is in\n//! [{label}](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/a.json).\n"
        )
    };
    scratch.stage("lib.rs", &comment("azure-rest-api-specs@66d4f18b"));
    scratch.stage("notes.txt", &comment("azure-rest-api-specs@66d4f18b"));

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains("error: lib.rs:2: The link's text names commit 66d4f18b, and its URL names commit fa06e2af. Write azure-rest-api-specs@fa06e2af, or link the commit that the text names."),
        "{output}"
    );
    assert!(!output.contains("notes.txt"), "{output}");

    scratch.stage("lib.rs", &comment("azure-rest-api-specs@fa06e2af"));

    let fixed = scratch.xtask(&["lint", "--staged"]);

    assert_eq!(fixed.status.code(), Some(0), "{}", text(&fixed));
}

#[test]
fn a_source_that_makes_its_own_named_pipe_fails() {
    let scratch = Scratch::new("pipes");
    // The name is built here so that this file doesn't break the rule.
    let program = concat!("mk", "fifo");
    let source = format!("fn pipe() {{\n    Command::new(\"{program}\");\n}}\n");
    scratch.stage("tests/pipe.rs", &source);
    scratch.stage("xtask/tests/support/pipe.rs", &source);

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&format!(
            "error: tests/pipe.rs:2: This line contains the quoted program name `{program}`."
        )),
        "{output}"
    );
    assert!(
        !output.contains("error: xtask/tests/support/pipe.rs"),
        "{output}"
    );
}

#[test]
fn an_unpinned_image_fails_in_both_checks_and_an_unneeded_entry_in_the_full_one() {
    let scratch = Scratch::new("versions");
    let page = |image: &str| format!("# Run\n\n```shell\npodman run {image} sleep\n```\n");
    scratch.stage("docs/run.md", &page("mcr.microsoft.com/azure-cli:2.94.1"));

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    assert!(
        output.contains(
            "error: docs/run.md:4: The image mcr.microsoft.com/azure-cli:2.94.1 has no digest."
        ),
        "{output}"
    );

    let digest = "0".repeat(64);
    scratch.stage(
        "docs/run.md",
        &page(&format!(
            "mcr.microsoft.com/azure-cli:2.94.1@sha256:{digest}"
        )),
    );

    let fixed = scratch.xtask(&["lint-content"]);

    assert_eq!(fixed.status.code(), Some(0), "{}", text(&fixed));

    // A repository that holds the rule's list is checked for entries it doesn't need.
    scratch.stage("xtask/src/content/versions.rs", "\n");

    let stale = scratch.xtask(&["lint-content"]);

    let output = text(&stale);
    assert_eq!(stale.status.code(), Some(1), "{output}");
    assert!(
        output.contains("error: xtask/src/content/versions.rs:1: Nothing needs the listed entry for actions/checkout"),
        "{output}"
    );
}

#[test]
fn a_whole_digest_passes_and_a_truncated_one_fails() {
    let scratch = Scratch::new("digests");
    let stage = |digest: &str| {
        scratch.stage(
            "Containerfile",
            &format!("FROM debian:12@sha256:{digest}\n"),
        );
        scratch.stage(
            "docs/run.md",
            &format!("# Run\n\n```shell\npodman pull ghcr.io/owner/tool:1@sha256:{digest}\n```\n"),
        );
    };
    stage(&"0".repeat(64));

    let full = scratch.xtask(&["lint-content"]);

    assert_eq!(full.status.code(), Some(0), "{}", text(&full));

    stage(&"0".repeat(63));

    let truncated = scratch.xtask(&["lint-content"]);

    let output = text(&truncated);
    assert_eq!(truncated.status.code(), Some(1), "{output}");
    for place in [
        "error: Containerfile:1: The image debian:12@sha256:",
        "error: docs/run.md:4: The image ghcr.io/owner/tool:1 has no digest.",
    ] {
        assert!(output.contains(place), "{output}");
    }
}

#[test]
fn text_that_follows_a_digest_fails_unless_it_ends_the_reference() {
    let scratch = Scratch::new("digest-ends");
    let digest = format!("@sha256:{}", "0".repeat(64));
    let stage = |ends: &[&str]| {
        let commands: Vec<String> = ends
            .iter()
            .map(|end| format!("podman run \"ghcr.io/owner/tool:1{digest}{end}"))
            .collect();
        scratch.stage(
            "docs/run.md",
            &format!("# Run\n\n```shell\n{}\n```\n", commands.join("\n")),
        );
        let bases: Vec<String> = ends
            .iter()
            .filter(|end| !end.starts_with([' ', '"']))
            .map(|end| format!("FROM debian:12{digest}{end}"))
            .collect();
        scratch.stage("Containerfile", &format!("{}\n", bases.join("\n")));
    };
    stage(&[
        "\"", "'", "`", ")", "]", ",a", ".", ";", "|cat", "}", " \\", "\".",
    ]);

    let ended = scratch.xtask(&["lint-content"]);

    assert_eq!(ended.status.code(), Some(0), "{}", text(&ended));

    for end in ["-x", ".x", "@sha256:abc"] {
        stage(&[end]);

        let followed = scratch.xtask(&["lint-content"]);

        let output = text(&followed);
        assert_eq!(followed.status.code(), Some(1), "{end}: {output}");
        for place in [
            "error: Containerfile:1: The image debian:12@sha256:",
            "error: docs/run.md:4: The image ghcr.io/owner/tool:1 has no digest.",
        ] {
            assert!(output.contains(place), "{end}: {output}");
        }
    }
}

#[test]
fn the_full_check_runs_the_layout_rules_and_the_staged_check_leaves_them_out() {
    let scratch = Scratch::new("layout");
    scratch.stage(".editorconfig", EDITORCONFIG);
    scratch.stage(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/out\"]\n\n[workspace.dependencies]\nserde = \"1\"\n",
    );
    for folder in ["crates/a/tests", "crates/out"] {
        fs::create_dir_all(scratch.dir.join(folder)).unwrap();
    }
    scratch.stage(
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\nautotests = false\n\n[dependencies]\nserde = \"1\"\n",
    );
    scratch.stage("crates/out/Cargo.toml", "[dependencies]\nserde = \"1\"\n");
    scratch.stage(
        "crates/a/tests/main.rs",
        "mod declared; // one executable\n",
    );
    scratch.stage("crates/a/tests/declared.rs", "\n");
    scratch.stage("crates/a/tests/stray.rs", "\n");

    let full = scratch.xtask(&["lint-content"]);
    let output = text(&full);
    assert!(!full.status.success(), "{output}");
    assert!(
        output.contains("error: crates/a/Cargo.toml:6: serde has its version in [workspace.dependencies] of Cargo.toml."),
        "{output}"
    );
    assert!(
        output.contains("error: crates/a/tests/stray.rs:1: This crate builds its integration tests as one executable, and nothing builds this file."),
        "{output}"
    );
    assert!(!output.contains("crates/out"), "{output}");
    assert!(!output.contains("declared.rs"), "{output}");
    assert!(
        output.contains("break the content rules in 2 places"),
        "{output}"
    );

    let staged = scratch.xtask(&["lint-content", "--staged"]);
    assert!(staged.status.success(), "{}", text(&staged));

    scratch.stage("crates/a/Cargo.toml", "[dependencies\n");
    let broken = text(&scratch.xtask(&["lint-content"]));
    assert!(
        broken
            .contains("error: crates/a/Cargo.toml:1: The layout rules can't read this manifest: "),
        "{broken}"
    );
}

/// A registry with Graph and Key Vault, whose `paths` hold the test files in `graph` and `vault`,
/// and a `shared` list of `shared`.
fn registry(graph: &[&str], vault: &[&str], shared: &[&str]) -> String {
    let list = |paths: &[&str]| {
        paths
            .iter()
            .map(|path| ["      - ", path, "\n"].concat())
            .collect::<String>()
    };
    let shared: String = shared
        .iter()
        .map(|path| ["  - ", path, "\n"].concat())
        .collect();
    format!(
        "shared:\n{shared}services:\n  - short: graph\n    name: Graph\n    paths:\n{}  - short: key-vault\n    name: Key Vault\n    paths:\n{}",
        list(graph),
        list(vault)
    )
}

#[test]
fn a_test_file_needs_one_owner_in_the_registry() {
    let scratch = Scratch::new("owners");
    fs::create_dir_all(scratch.dir.join("crates/azure-double/tests")).unwrap();
    fs::create_dir_all(scratch.dir.join("docs/services")).unwrap();
    let graph = "crates/azure-double/tests/graph_bearer.rs";
    let vault = "crates/azure-double/tests/key_vault_backup.rs";
    let platform = "crates/azure-double/tests/cli.rs";
    for file in [graph, vault, platform] {
        scratch.stage(file, "\n");
    }
    scratch.stage(
        "docs/services/services.yaml",
        &registry(&[graph], &[], &[platform]),
    );

    let unowned = scratch.xtask(&["lint-content"]);

    let output = text(&unowned);
    assert_eq!(unowned.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&format!("error: {vault}:1: No service's `paths` and no `shared` entry in docs/services/services.yaml match this test file")),
        "{output}"
    );
    assert!(!output.contains(&format!("{graph}:")), "{output}");
    assert!(!output.contains(&format!("{platform}:")), "{output}");
    assert!(
        output.contains("break the content rules in 1 place"),
        "{output}"
    );

    scratch.stage(
        "docs/services/services.yaml",
        &registry(&[graph], &[vault], &[platform]),
    );

    let owned = scratch.xtask(&["lint-content"]);

    assert_eq!(owned.status.code(), Some(0), "{}", text(&owned));
}

/// A commit that moves a linked test fails the staged check, as the pre-commit hook runs it, until
/// `cargo xtask test-links` updates the link.
#[test]
fn a_commit_that_moves_a_linked_test_fails_until_test_links_updates_the_link() {
    let scratch = Scratch::new("test-links");
    let test = "tests/acceptance/key-vault/run.py";
    let page = "docs/services/key-vault/README.md";
    scratch.stage("docs/services/services.yaml", &registry(&[], &[test], &[]));
    scratch.stage(test, "import os\ndef test_peek():\n    pass\n");
    scratch.stage(
        page,
        "# Key Vault\n\n## Emulated scenarios\n\n| Scenario | What your test sees | Tests | |\n|---|---|---|---|\n| Peek | The value. | [`test_peek.py`](../../../tests/acceptance/key-vault/run.py#L2) | |\n",
    );
    scratch.git(["commit", "--quiet", "-m", "Link the test."]);
    scratch.stage(
        test,
        "import os\nimport sys\n\ndef test_peek():\n    pass\n",
    );

    let moved = scratch.xtask(&["lint", "--staged"]);

    let output = text(&moved);
    assert_eq!(moved.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&format!("error: {page}:7: The link ../../../tests/acceptance/key-vault/run.py#L2 names a line that doesn't define the test, which line 4 does. Run `cargo xtask test-links` to update it.")),
        "{output}"
    );

    let fixed = scratch.xtask(&["test-links", &scratch.dir.to_string_lossy()]);
    assert_eq!(fixed.status.code(), Some(0), "{}", text(&fixed));
    scratch.git(["add", page]);

    let updated = scratch.xtask(&["lint", "--staged"]);

    assert_eq!(updated.status.code(), Some(0), "{}", text(&updated));
}

/// `cargo xtask test-links` fails on a registered service's page that it can't read, rather than
/// reporting every link current, and skips a registered service that has no page.
#[test]
fn test_links_fails_on_a_page_it_cannot_read() {
    let scratch = Scratch::new("test-links-unreadable");
    let page = "docs/services/key-vault/README.md";
    scratch.write("docs/services/services.yaml", &registry(&[], &[], &[]));
    scratch.write(page, "# Key Vault\n");
    fs::write(scratch.dir.join(page), b"# Key Vault \xff\n").expect("the page is written");

    let unreadable = scratch.xtask(&["test-links", &scratch.dir.to_string_lossy()]);

    let output = text(&unreadable);
    assert_eq!(unreadable.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&format!("could not read {page}: ")),
        "{output}"
    );
    assert!(!output.contains("Each test link names"), "{output}");
}

/// `cargo xtask test-links` refuses a service folder that links outside the workspace and leaves
/// the page there unchanged, though its link is stale.
#[test]
fn test_links_refuses_a_linked_service_folder() {
    let scratch = Scratch::new("test-links-linked");
    let test = "tests/acceptance/key-vault/run.py";
    scratch.write("docs/services/services.yaml", &registry(&[], &[test], &[]));
    scratch.write(test, "import os\n\ndef test_peek():\n    pass\n");
    let page = "# Key Vault\n\n## Emulated scenarios\n\n| Scenario | What your test sees | Tests | |\n|---|---|---|---|\n| Peek | The value. | [`test_peek.py`](../../../tests/acceptance/key-vault/run.py#L2) | |\n";
    scratch.write("outside/README.md", page);
    link::link_folder(
        &scratch.dir.join("outside"),
        &scratch.dir.join("docs/services/key-vault"),
    );

    let refused = scratch.xtask(&["test-links", &scratch.dir.to_string_lossy()]);

    let output = text(&refused);
    assert_eq!(refused.status.code(), Some(1), "{output}");
    assert!(
        output.contains(
            "docs/services/key-vault: This is a link or isn't a regular file. Replace it with one in the workspace."
        ),
        "{output}"
    );
    assert_eq!(
        fs::read_to_string(scratch.dir.join("outside/README.md")).expect("the page is read"),
        page
    );
}

/// The staged check leaves the icon alone, because a service build commits the coverage table
/// before a later step writes the row.
#[test]
fn a_service_marked_implemented_needs_a_complete_row_in_the_coverage_table() {
    let scratch = Scratch::new("service-icons");
    fs::create_dir_all(scratch.dir.join("docs")).unwrap();
    let page = |icon: &str| {
        format!(
            "# API coverage\n\n<!-- coverage:start -->\n|  | Service |\n|---|---|\n| {icon} | [Vault](services/vault/README.md) |\n<!-- coverage:end -->\n"
        )
    };
    scratch.stage("docs/services/vault/README.md", "# Vault\n");
    scratch.stage(
        "docs/services.md",
        "# Services\n\n|  | Service |\n|---|---|\n| ✅ | Vault, [secrets](services/vault/README.md) |\n",
    );
    scratch.stage("docs/api-coverage.md", &page("🟡"));

    let refused = scratch.xtask(&["lint-content"]);
    let staged = scratch.xtask(&["lint-content", "--staged"]);

    let output = text(&refused);
    assert_eq!(refused.status.code(), Some(1), "{output}");
    assert!(
        output.contains("error: docs/services.md:5: The row has a ✅, but the service has no ✅ in the generated table under API Coverage. Use 🟡 when part of the service is implemented, or ❌ when nothing is."),
        "{output}"
    );
    assert!(
        output.contains("break the content rules in 1 place"),
        "{output}"
    );
    assert_eq!(staged.status.code(), Some(0), "{}", text(&staged));

    scratch.stage("docs/api-coverage.md", &page("✅"));

    let allowed = scratch.xtask(&["lint-content"]);

    assert_eq!(allowed.status.code(), Some(0), "{}", text(&allowed));
}

#[test]
fn a_test_file_that_two_owners_match_is_reported_with_both() {
    let scratch = Scratch::new("owners-two");
    fs::create_dir_all(scratch.dir.join("crates/azure-double/tests")).unwrap();
    fs::create_dir_all(scratch.dir.join("docs/services")).unwrap();
    let file = "crates/azure-double/tests/graph_bearer.rs";
    scratch.stage(file, "\n");
    scratch.stage(
        "docs/services/services.yaml",
        &registry(
            &[file],
            &["crates/azure-double/tests/**"],
            &["crates/azure-double/tests/graph_bearer.rs"],
        ),
    );

    let output = scratch.xtask(&["lint-content"]);

    let out = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(
        out.contains(&format!(
            "error: {file}:1: 3 owners match this test file: graph, key-vault, shared."
        )),
        "{out}"
    );
}

/// The places the package registry rule reports after `files` are staged.
fn registry_findings(name: &str, files: &[(&str, &str)]) -> Vec<String> {
    let scratch = Scratch::new(name);
    for (path, contents) in files {
        scratch.stage(path, contents);
    }

    let staged = scratch.xtask(&["lint", "--staged"]);

    let output = text(&staged);
    assert_eq!(staged.status.code(), Some(1), "{output}");
    let mut found: Vec<String> = output
        .lines()
        .filter_map(|line| line.strip_prefix("error: ")?.split_once(": The "))
        .map(|(place, _)| place.to_owned())
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn an_npm_source_other_than_the_public_registry_fails() {
    let found = registry_findings(
        "registries-npm",
        &[
            (
                "app/package-lock.json",
                r#"{
  "name": "app",
  "lockfileVersion": 3,
  "requires": true,
  "packages": {
    "": { "name": "app", "dependencies": { "resolved": "^1.0.0" } },
    "node_modules/a": {
      "version": "1.0.0",
      "resolved": "https://registry.npmjs.org/a/-/a-1.0.0.tgz",
      "funding": { "url": "https://example.test/fund" }
    },
    "node_modules/b": { "resolved": "packages/b", "link": true },
    "node_modules/c": {
      "version": "1.0.0",
      "resolved": "https://feed.example/npm/c/-/c-1.0.0.tgz"
    },
    "node_modules/d": {
      "resolved": "git+ssh://git@example.test/d.git#0123456"
    }
  }
}
"#,
            ),
            // Lockfile version 1 nests its records.
            (
                "old/npm-shrinkwrap.json",
                r#"{
  "name": "old",
  "lockfileVersion": 1,
  "dependencies": {
    "a": {
      "version": "1.0.0",
      "resolved": "https://registry.npmjs.org.example/a/-/a-1.0.0.tgz",
      "dependencies": {
        "b": {
          "version": "1.0.0",
          "resolved": "https://registry.npmjs.org@feed.example/b.tgz"
        }
      }
    }
  }
}
"#,
            ),
            (
                ".npmrc",
                "registry=https://registry.npmjs.org/\n\
                 //registry.npmjs.org/:_authToken=token\n\
                 @org:registry=https://feed.example/npm/\n\
                 //feed.example/npm/:_authToken=token\n",
            ),
            (
                "look/.npmrc",
                "# registry=https://feed.example/\n; @org:registry=https://feed.example/\n",
            ),
        ],
    );

    assert_eq!(
        found,
        [
            ".npmrc:3",
            ".npmrc:4",
            "app/package-lock.json:15",
            "app/package-lock.json:18",
            "old/npm-shrinkwrap.json:11",
            "old/npm-shrinkwrap.json:7",
        ]
    );
}

#[test]
fn a_crate_source_other_than_crates_io_fails() {
    let found = registry_findings(
        "registries-cargo",
        &[
            (
                "Cargo.lock",
                r#"version = 4

[[package]]
name = "a"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "b"
version = "1.0.0"
source = "sparse+https://example.invalid/index/"

[[package]]
name = "c"
version = "1.0.0"
source = "git+https://example.invalid/c.git#0123456"

[[package]]
name = "local"
version = "0.1.0"
"#,
            ),
            (
                "app/.cargo/config.toml",
                r#"[alias]
xtask = "run --package xtask --"

[source.crates-io]
replace-with = "mirror"

[source.mirror]
registry = "sparse+https://example.invalid/index/"

[registries.crates-io]
protocol = "sparse"

[registries.other]
index = "sparse+https://example.invalid/index/"
"#,
            ),
            // The `deny` command's fixtures name other sources on purpose.
            (
                "tests/deny-fixtures/git/Cargo.lock",
                "[[package]]\nsource = \"git+https://example.invalid/a.git\"\n",
            ),
        ],
    );

    assert_eq!(
        found,
        [
            "Cargo.lock:11",
            "Cargo.lock:16",
            "app/.cargo/config.toml:13",
            "app/.cargo/config.toml:5",
            "app/.cargo/config.toml:7",
        ]
    );
}

#[test]
fn a_nuget_or_python_source_other_than_the_public_one_fails() {
    let found = registry_findings(
        "registries-nuget-python",
        &[
            (
                "app/NuGet.Config",
                r#"<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <config>
    <add key="http_proxy" value="http://proxy.example:8080" />
  </config>
  <packageSources>
    <clear />
    <!-- <add key="old" value="https://feed.example/old/index.json" /> -->
    <add key="nuget.org" value="https://api.nuget.org/v3/index.json" protocolVersion="3" />
    <add key="folder" value="../packages" />
    <add key="other" value="https://feed.example/v3/index.json" />
    <add key="look" value="https://api.nuget.org.example/v3/index.json" />
  </packageSources>
</configuration>
"#,
            ),
            (
                "tools/requirements-lock.txt",
                "# See https://example.test/notes\n\
                 --index-url https://pypi.org/simple\n\
                 a==1.0  # https://example.test/a\n\
                 --extra-index-url=https://feed.example/simple\n\
                 b @ https://files.pythonhosted.org/packages/b.whl\n\
                 c @ git+https://example.test/c.git\n",
            ),
            (
                "look/constraints.txt",
                "--index-url https://pypi.org.example/simple\n",
            ),
            (
                "look/pip.conf",
                "; https://example.test/notes\n[global]\nindex-url = https://feed.example/simple\n",
            ),
        ],
    );

    assert_eq!(
        found,
        [
            "app/NuGet.Config:11",
            "app/NuGet.Config:12",
            "look/constraints.txt:1",
            "look/pip.conf:3",
            "tools/requirements-lock.txt:4",
            "tools/requirements-lock.txt:6",
        ]
    );
}

#[test]
fn equivalent_formatting_gives_the_same_package_source_findings() {
    let found = registry_findings(
        "registries-format",
        &[
            (
                "compact/package-lock.json",
                r#"{"lockfileVersion":3,"packages":{"node_modules/a":{"resolved":"https:\/\/registry.npmjs.org\/a.tgz"},"node_modules/c":{"resolved" : "https:\/\/feed.example\/c.tgz"}}}"#,
            ),
            (
                "bom/package-lock.json",
                "\u{feff}{\"packages\": {\"node_modules/c\": {\"resolved\"\n:\n\"https://feed.example/c.tgz\"}}}\n",
            ),
            (
                "spaced/.cargo/config.toml",
                "[ source.crates-io ]\nreplace-with=\"mirror\"\n",
            ),
            (
                "inline/.cargo/config.toml",
                "source = { crates-io = { replace-with = \"mirror\" } }\n",
            ),
            (
                "dotted/.cargo/config",
                "source.crates-io.replace-with = \"mirror\"\n",
            ),
            (
                "public/.cargo/config.toml",
                "registries = { crates-io = { protocol = \"sparse\" } }\n[ source.crates-io ]\n",
            ),
            (
                "index/.cargo/config.toml",
                "[registries.crates-io]\nindex = \"sparse+https://example.invalid/index/\"\n",
            ),
            (
                "spaced/Cargo.lock",
                "[[ package ]]\n  source='git+https://example.invalid/a.git'\n",
            ),
            (
                "spaced/nuget.config",
                "\u{feff}<configuration><packageSources>\n<add\n  key='other'\n  value = 'https://feed.example/v3/index.json'></add>\n</packageSources></configuration>\n",
            ),
            (
                "spaced/requirements.txt",
                "-ihttps://pypi.org/simple\n\
                 -fhttps://files.pythonhosted.org/packages/\n\
                 a==1.0\t# https://example.test/a\n\
                 -ihttps://feed.example/simple\n",
            ),
        ],
    );

    assert_eq!(
        found,
        [
            "bom/package-lock.json:3",
            "compact/package-lock.json:1",
            "dotted/.cargo/config:1",
            "index/.cargo/config.toml:2",
            "inline/.cargo/config.toml:1",
            "spaced/.cargo/config.toml:2",
            "spaced/Cargo.lock:2",
            "spaced/nuget.config:4",
            "spaced/requirements.txt:4",
        ]
    );
}

#[test]
fn a_package_file_that_does_not_parse_is_reported() {
    let found = registry_findings(
        "registries-syntax",
        &[
            ("package-lock.json", "{\n  \"packages\": {,\n}\n"),
            ("Cargo.lock", "version = 4\n[[package]\n"),
            (".cargo/config.toml", "[source.crates-io\n"),
            ("nuget.config", "<configuration>\n<packageSources>\n"),
        ],
    );

    let files: Vec<&str> = found
        .iter()
        .filter_map(|place| Some(place.rsplit_once(':')?.0))
        .collect();
    assert_eq!(
        files,
        [
            ".cargo/config.toml",
            "Cargo.lock",
            "nuget.config",
            "package-lock.json",
        ]
    );
}

/// A YAML file with one operation.
const WIDGETS_YAML: &str = "\
operations:
  reads:
    heading: Route
    items:
      - method: GET
        path: /widgets
        summary: Lists the widgets.
        behavior: Returns every widget.
";

/// The page that holds the table of `WIDGETS_YAML`.
const WIDGETS_PAGE: &str = "# Widgets\n\n<!-- table:reads:start -->\n<!-- table:reads:end -->\n";

#[test]
fn a_tables_yaml_file_follows_the_wording_and_link_rules() {
    let scratch = Scratch::new("operations-page-rules");
    scratch.with_page_sources();
    scratch.stage(
        "docs/services/widgets/operations.yaml",
        &WIDGETS_YAML.replace(
            "behavior: Returns every widget.",
            "behavior: Returns every widget yet, as [the guide](missing.md) says.",
        ),
    );
    scratch.write("docs/services/widgets/operations.md", WIDGETS_PAGE);
    let written = scratch.xtask(&["pages", "."]);
    assert_eq!(written.status.code(), Some(0), "{}", text(&written));
    scratch.git(["add", "docs/services/widgets/operations.md"]);

    let checked = scratch.xtask(&["lint-content"]);

    let output = text(&checked);
    assert_eq!(checked.status.code(), Some(1), "{output}");
    assert!(
        output.contains(
            "error: docs/services/widgets/operations.yaml:8: \"yet\" dates the statement."
        ),
        "{output}"
    );
    assert!(
        output.lines().any(|line| line
            .starts_with("error: docs/services/widgets/operations.yaml:8:")
            && line.contains("missing.md")),
        "{output}"
    );
}

#[test]
fn a_table_that_differs_from_its_yaml_file_fails_with_the_command_that_writes_it() {
    let scratch = Scratch::new("operations-page");
    scratch.with_page_sources();
    scratch.stage("docs/services/widgets/operations.yaml", WIDGETS_YAML);
    scratch.write("docs/services/widgets/operations.md", WIDGETS_PAGE);
    let written = scratch.xtask(&["pages", "."]);
    assert_eq!(written.status.code(), Some(0), "{}", text(&written));
    scratch.git(["add", "docs/services/widgets/operations.md"]);
    let read = || {
        fs::read_to_string(scratch.dir.join("docs/services/widgets/operations.md"))
            .expect("the page is there")
    };

    let current = scratch.xtask(&["lint-content"]);
    assert_eq!(current.status.code(), Some(0), "{}", text(&current));

    scratch.write(
        "docs/services/widgets/operations.md",
        &read().replace("Lists the widgets.", "Lists every widget."),
    );
    let message = "The tables differ from what docs/services/widgets/operations.yaml gives. Make the change in docs/services/widgets/operations.yaml and run `cargo xtask pages`.";
    let stale = scratch.xtask(&["lint-content"]);
    let output = text(&stale);
    assert_eq!(stale.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&format!(
            "error: docs/services/widgets/operations.md:1: {message}"
        )),
        "{output}"
    );
    let checked = scratch.xtask(&["pages", "--check", "."]);
    let output = text(&checked);
    assert_eq!(checked.status.code(), Some(1), "{output}");
    assert!(output.contains(message), "{output}");
    let rewritten = scratch.xtask(&["pages", "."]);
    assert!(
        text(&rewritten).contains("Wrote docs/services/widgets/operations.md."),
        "{}",
        text(&rewritten)
    );
    let current = scratch.xtask(&["pages", "--check", "."]);
    let output = text(&current);
    assert_eq!(current.status.code(), Some(0), "{output}");
    assert!(
        output.contains("The generated pages are current."),
        "{output}"
    );

    scratch.write(
        "docs/services/widgets/operations.yaml",
        &WIDGETS_YAML.replace("        summary: Lists the widgets.\n", ""),
    );
    let broken = scratch.xtask(&["lint-content"]);
    let output = text(&broken);
    assert_eq!(broken.status.code(), Some(1), "{output}");
    let problem = "docs/services/widgets/operations.yaml:5: the row has no `summary`. Fix it and run `cargo xtask pages`.";
    assert!(output.contains(&format!("error: {problem}")), "{output}");
    let written = read();
    for args in [&["pages", "--check", "."][..], &["pages", "."][..]] {
        let refused = scratch.xtask(args);
        let output = text(&refused);
        assert_eq!(refused.status.code(), Some(1), "{args:?}: {output}");
        assert!(output.contains(problem), "{args:?}: {output}");
        assert_eq!(read(), written, "{args:?}");
    }

    scratch.git(["rm", "-f", "-q", "docs/services/widgets/operations.yaml"]);
    let orphan = "The page has table markers but docs/services/widgets/operations.yaml doesn't exist. Restore the file or remove the markers.";
    for args in [
        &["lint-content"][..],
        &["pages", "--check", "."][..],
        &["pages", "."][..],
    ] {
        let refused = scratch.xtask(args);
        let output = text(&refused);
        assert_eq!(refused.status.code(), Some(1), "{args:?}: {output}");
        assert!(output.contains(orphan), "{args:?}: {output}");
    }
}

#[test]
fn a_broken_link_in_a_folded_yaml_value_names_the_line_the_value_starts_on() {
    let scratch = Scratch::new("yaml-folded-link");
    scratch.stage(
        "docs/services/widgets/widgets.yaml",
        "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /widgets\n        summary: Lists the widgets.\n        behavior: >\n          Returns them.\n\n\n          See [the guide](missing.md).\n",
    );
    let output = scratch.xtask(&["lint-content"]);
    let out = text(&output);
    assert!(!output.status.success(), "{out}");
    assert!(
        out.contains("error: docs/services/widgets/widgets.yaml:9: "),
        "{out}"
    );
}

#[test]
fn a_broken_link_in_a_yaml_block_scalar_fails() {
    let scratch = Scratch::new("yaml-link");
    scratch.stage(
        "docs/services/widgets/widgets.yaml",
        "operations:\n  reads:\n    heading: Route\n    items:\n      - method: GET\n        path: /widgets\n        summary: Lists the widgets.\n        behavior: |\n          Returns them.\n\n          See [the guide](missing.md).\n",
    );
    let output = scratch.xtask(&["lint-content"]);
    let out = text(&output);
    assert!(!output.status.success(), "{out}");
    assert!(
        out.contains("The link target missing.md names docs/services/widgets/missing.md"),
        "{out}"
    );
    assert!(
        out.contains("error: docs/services/widgets/widgets.yaml:11: "),
        "{out}"
    );
}

#[test]
fn a_long_cell_on_a_generated_azure_devops_page_fails_both_checks() {
    let scratch = Scratch::new("long-cell-devops");
    let pages = ["evidence.md", "extensions.md", "git.md"]
        .map(|name| format!("docs/services/azure-devops/{name}"));
    let table = format!("| A |\n|---|\n| {} |\n", "a".repeat(81));
    for page in &pages {
        scratch.stage(page, &table);
    }

    for args in [&["lint-content"][..], &["lint-content", "--staged"]] {
        let output = scratch.xtask(args);
        let out = text(&output);
        assert!(!output.status.success(), "{out}");
        for page in &pages {
            assert!(
                out.contains(&format!(
                    "error: {page}:3: The table cell shows 81 characters, over the limit of 80."
                )),
                "{page}: {out}"
            );
        }
    }
}

/// A Rust literal that names a public cloud host, and what the full check reports for it.
const PUBLIC_HOST: &str = "const HOST: &str = \"management.azure.com\";\n";

fn cloud_finding(path: &str) -> String {
    format!("error: {path}:1: This literal names the public cloud host management.azure.com.")
}

/// The cloud name rule finds each declaration's file as the compiler does. The test-only
/// declaration's `path` attribute loads `fixtures.rs`, so it says nothing about `shared.rs`, which
/// the production declaration's `path` attribute compiles.
#[test]
fn the_cloud_name_rule_reads_a_file_that_a_production_path_attribute_names() {
    let scratch = Scratch::new("cloud-path");
    scratch.stage(
        "crates/a/src/lib.rs",
        "#[cfg_attr(not(test), cfg(test))]\n#[path = \"fixtures.rs\"]\nmod shared;\n\
         #[path = \"shared.rs\"]\nmod product;\n",
    );
    scratch.stage("crates/a/src/shared.rs", PUBLIC_HOST);
    scratch.stage("crates/a/src/fixtures.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&cloud_finding("crates/a/src/shared.rs")),
        "{output}"
    );
    assert!(!output.contains("crates/a/src/fixtures.rs"), "{output}");
}

/// A `path` that only some builds apply leaves the declaration's file unsettled, so the rule reads
/// each file the declaration may load, even one that a test-only declaration also names.
#[test]
fn the_cloud_name_rule_reads_each_file_an_unsettled_path_may_name() {
    let scratch = Scratch::new("cloud-unsettled-path");
    scratch.stage(
        "crates/a/src/lib.rs",
        "#[cfg(test)]\nmod shared;\n#[cfg_attr(feature = \"live\", path = \"shared.rs\")]\nmod product;\n",
    );
    scratch.stage("crates/a/src/shared.rs", PUBLIC_HOST);
    scratch.stage("crates/a/src/product.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for file in ["crates/a/src/shared.rs", "crates/a/src/product.rs"] {
        assert!(output.contains(&cloud_finding(file)), "{file}: {output}");
    }
}

/// An inline module's `path` attribute names the folder of the modules declared inside it, so the
/// production `product` module loads `wrapper/shared.rs`, the file the test-only `wrapper` module
/// loads too, and the rule reads it. The attribute may be written before the module or inside it.
#[test]
fn the_cloud_name_rule_reads_a_file_an_inline_module_path_loads() {
    for (name, product) in [
        (
            "cloud-inline-path",
            "#[path = \"wrapper\"]\nmod product {\n    mod shared;\n}\n",
        ),
        (
            "cloud-inline-inner-path",
            "mod product {\n    #![path = \"wrapper\"]\n    mod shared;\n}\n",
        ),
    ] {
        let scratch = Scratch::new(name);
        scratch.stage(
            "crates/a/src/lib.rs",
            &format!(
                "#[cfg(test)]\nmod wrapper {{\n    mod shared;\n}}\n#[cfg(not(test))]\n{product}"
            ),
        );
        scratch.stage("crates/a/src/wrapper/shared.rs", PUBLIC_HOST);

        let tree = scratch.xtask(&["lint-content"]);

        let output = text(&tree);
        assert_eq!(tree.status.code(), Some(1), "{name}: {output}");
        assert!(
            output.contains(&cloud_finding("crates/a/src/wrapper/shared.rs")),
            "{name}: {output}"
        );
    }
}

/// In a module file that isn't a crate root or `mod.rs`, an inline module's `path` attribute is
/// still relative to the file's own folder, so `outer.rs`'s production `product` module loads
/// `wrapper/shared.rs`, not `outer/wrapper/shared.rs`, and the rule reads it although a test-only
/// declaration also names it.
#[test]
fn the_cloud_name_rule_reads_a_file_an_inline_module_path_loads_from_a_module_file() {
    let scratch = Scratch::new("cloud-inline-path-module");
    scratch.stage(
        "crates/a/src/lib.rs",
        "mod outer;\n#[cfg(test)]\n#[path = \"wrapper/shared.rs\"]\nmod fixture;\n",
    );
    scratch.stage(
        "crates/a/src/outer.rs",
        "#[path = \"wrapper\"]\nmod product {\n    mod shared;\n}\n",
    );
    scratch.stage("crates/a/src/wrapper/shared.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&cloud_finding("crates/a/src/wrapper/shared.rs")),
        "{output}"
    );
}

/// An inline module's `path` that only some builds apply leaves the folder of the modules inside
/// it unsettled, so the rule reads each file they may load, even one that a test-only module also
/// loads.
#[test]
fn the_cloud_name_rule_reads_each_file_an_unsettled_inline_module_path_may_load() {
    let scratch = Scratch::new("cloud-inline-unsettled-path");
    scratch.stage(
        "crates/a/src/lib.rs",
        "#[cfg(test)]\nmod wrapper {\n    mod shared;\n}\n\
         #[cfg_attr(feature = \"live\", path = \"wrapper\")]\nmod product {\n    mod shared;\n}\n",
    );
    scratch.stage("crates/a/src/wrapper/shared.rs", PUBLIC_HOST);
    scratch.stage("crates/a/src/product/shared.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for file in [
        "crates/a/src/wrapper/shared.rs",
        "crates/a/src/product/shared.rs",
    ] {
        assert!(output.contains(&cloud_finding(file)), "{file}: {output}");
    }
}

/// Cargo builds each binary root in production, whether it finds the root in `src/bin` or the
/// manifest names it, so the rule reads the root even when a test module loads it too.
#[test]
fn the_cloud_name_rule_reads_a_binary_root_that_a_test_module_loads() {
    let scratch = Scratch::new("cloud-binary-root");
    scratch.stage(
        "crates/a/src/lib.rs",
        "#[cfg(test)]\n#[path = \"bin/tool.rs\"]\nmod fixture;\n",
    );
    scratch.stage(
        "crates/a/src/bin/tool.rs",
        &format!("{PUBLIC_HOST}fn main() {{}}\n"),
    );
    scratch.stage(
        "crates/b/Cargo.toml",
        "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [[bin]]\nname = \"run\"\npath = \"src/tools/run.rs\"\n",
    );
    scratch.stage(
        "crates/b/src/lib.rs",
        "#[cfg(test)]\n#[path = \"tools/run.rs\"]\nmod fixture;\n",
    );
    scratch.stage(
        "crates/b/src/tools/run.rs",
        &format!("{PUBLIC_HOST}fn main() {{}}\n"),
    );

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for file in ["crates/a/src/bin/tool.rs", "crates/b/src/tools/run.rs"] {
        assert!(output.contains(&cloud_finding(file)), "{file}: {output}");
    }
}

/// A binary root declares its modules in its own folder, as a library root does, so a module that
/// the binary compiles is read even when a test module loads its file too.
#[test]
fn the_cloud_name_rule_reads_a_module_that_a_binary_root_declares() {
    let scratch = Scratch::new("cloud-binary-module");
    scratch.stage(
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [[bin]]\nname = \"run\"\npath = \"src/tools/run.rs\"\n",
    );
    scratch.stage(
        "crates/a/src/lib.rs",
        "#[cfg(test)]\n#[path = \"tools/helper.rs\"]\nmod helper;\n",
    );
    scratch.stage("crates/a/src/tools/run.rs", "mod helper;\n\nfn main() {}\n");
    scratch.stage("crates/a/src/tools/helper.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&cloud_finding("crates/a/src/tools/helper.rs")),
        "{output}"
    );
}

/// A target that the manifest names replaces the one Cargo would find with the same name: a
/// `[[bin]]` named `tool` with a `path` replaces `src/bin/tool.rs`, one named for the package
/// replaces `src/main.rs`, and a `[lib]` `path` replaces `src/lib.rs`. A file that only a test
/// module loads then is test code, while the root the manifest names is read.
#[test]
fn the_cloud_name_rule_skips_an_inferred_root_that_the_manifest_replaces() {
    let scratch = Scratch::new("cloud-replaced-root");
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n")
    };
    let binary = format!("{PUBLIC_HOST}fn main() {{}}\n");
    scratch.stage(
        "crates/a/Cargo.toml",
        &format!(
            "{}[[bin]]\nname = \"tool\"\npath = \"src/real.rs\"\n",
            package("a")
        ),
    );
    scratch.stage(
        "crates/a/src/lib.rs",
        "#[cfg(test)]\n#[path = \"bin/tool.rs\"]\nmod fixture;\n",
    );
    scratch.stage("crates/a/src/bin/tool.rs", &binary);
    scratch.stage("crates/a/src/real.rs", &binary);
    scratch.stage(
        "crates/b/Cargo.toml",
        &format!(
            "{}[[bin]]\nname = \"b\"\npath = \"src/run.rs\"\n",
            package("b")
        ),
    );
    scratch.stage(
        "crates/b/src/lib.rs",
        "#[cfg(test)]\n#[path = \"main.rs\"]\nmod fixture;\n",
    );
    scratch.stage("crates/b/src/main.rs", &binary);
    scratch.stage("crates/b/src/run.rs", "fn main() {}\n");
    scratch.stage(
        "crates/c/Cargo.toml",
        &format!("{}[lib]\npath = \"src/real_lib.rs\"\n", package("c")),
    );
    scratch.stage(
        "crates/c/src/real_lib.rs",
        &format!("{PUBLIC_HOST}#[cfg(test)]\n#[path = \"lib.rs\"]\nmod fixture;\n"),
    );
    scratch.stage("crates/c/src/lib.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for file in ["crates/a/src/real.rs", "crates/c/src/real_lib.rs"] {
        assert!(output.contains(&cloud_finding(file)), "{file}: {output}");
    }
    for file in [
        "crates/a/src/bin/tool.rs",
        "crates/b/src/main.rs",
        "crates/c/src/lib.rs",
    ] {
        assert!(!output.contains(file), "{file}: {output}");
    }
}

/// A build script, or another root outside `src`, compiles the modules it declares in production,
/// so a file under `src` that it loads is read even when a test module loads that file too. The
/// rule follows the declarations of a module file outside `src` that such a root loads.
#[test]
fn the_cloud_name_rule_reads_a_module_that_a_root_outside_src_loads() {
    let scratch = Scratch::new("cloud-build-script");
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
    };
    let test_module = "#[cfg(test)]\nmod support;\n";
    scratch.stage("crates/a/Cargo.toml", &package("a"));
    scratch.stage(
        "crates/a/build.rs",
        "#[path = \"src/support.rs\"]\nmod support;\n\nfn main() {}\n",
    );
    scratch.stage(
        "crates/b/Cargo.toml",
        &format!("{}build = \"tools/gen.rs\"\n", package("b")),
    );
    scratch.stage(
        "crates/b/tools/gen.rs",
        "#[path = \"../src/support.rs\"]\nmod support;\n\nfn main() {}\n",
    );
    scratch.stage("crates/c/Cargo.toml", &package("c"));
    scratch.stage("crates/c/build.rs", "mod helpers;\n\nfn main() {}\n");
    scratch.stage(
        "crates/c/helpers.rs",
        "#[path = \"src/support.rs\"]\nmod support;\n",
    );
    for krate in ["a", "b", "c"] {
        scratch.stage(&format!("crates/{krate}/src/lib.rs"), test_module);
        scratch.stage(&format!("crates/{krate}/src/support.rs"), PUBLIC_HOST);
    }

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for krate in ["a", "b", "c"] {
        let file = format!("crates/{krate}/src/support.rs");
        assert!(output.contains(&cloud_finding(&file)), "{file}: {output}");
    }
}

/// Production modules can leave `src` and come back. The library loads `helpers.rs` outside
/// `src`, which loads `src/support.rs`, and the build script loads `src/mid.rs`, which loads
/// `tools/far.rs`, which loads `src/deep.rs`. A test-only declaration of each file in `src` doesn't
/// hide a host in it, because production compiles it too.
#[test]
fn the_cloud_name_rule_follows_production_modules_across_src() {
    let scratch = Scratch::new("cloud-across-src");
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
    };
    scratch.stage("crates/a/Cargo.toml", &package("a"));
    scratch.stage(
        "crates/a/src/lib.rs",
        "#[path = \"../helpers.rs\"]\nmod helpers;\n",
    );
    scratch.stage(
        "crates/a/helpers.rs",
        "#[path = \"src/support.rs\"]\nmod support;\n",
    );
    scratch.stage(
        "crates/a/build.rs",
        "#[cfg(test)]\n#[path = \"src/support.rs\"]\nmod support;\n\nfn main() {}\n",
    );
    scratch.stage("crates/a/src/support.rs", PUBLIC_HOST);
    scratch.stage("crates/b/Cargo.toml", &package("b"));
    scratch.stage(
        "crates/b/build.rs",
        "#[path = \"src/mid.rs\"]\nmod mid;\n\nfn main() {}\n",
    );
    scratch.stage(
        "crates/b/src/mid.rs",
        "#[path = \"../tools/far.rs\"]\nmod far;\n",
    );
    scratch.stage(
        "crates/b/tools/far.rs",
        "#[path = \"../src/deep.rs\"]\nmod deep;\n",
    );
    scratch.stage("crates/b/src/lib.rs", "#[cfg(test)]\nmod deep;\n");
    scratch.stage("crates/b/src/deep.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for file in ["crates/a/src/support.rs", "crates/b/src/deep.rs"] {
        assert!(output.contains(&cloud_finding(file)), "{file}: {output}");
    }
}

/// Test-only status carries through files outside `src`. Only a test module loads `src/tests.rs`,
/// which loads `helpers.rs` outside `src`, which loads `src/fixture.rs`, so production never
/// compiles the fixture and the rule skips the host in it. It still reports the host in a
/// production module of the same library.
#[test]
fn the_cloud_name_rule_skips_a_test_only_module_chain_that_leaves_src() {
    let scratch = Scratch::new("cloud-test-chain");
    scratch.stage(
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    scratch.stage(
        "crates/a/src/lib.rs",
        "mod product;\n\n#[cfg(test)]\nmod tests;\n\n#[cfg(test)]\nmod fixture;\n",
    );
    scratch.stage("crates/a/src/product.rs", PUBLIC_HOST);
    scratch.stage(
        "crates/a/src/tests.rs",
        "#[path = \"../helpers.rs\"]\nmod helpers;\n",
    );
    scratch.stage(
        "crates/a/helpers.rs",
        "#[path = \"src/fixture.rs\"]\nmod fixture;\n",
    );
    scratch.stage("crates/a/src/fixture.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&cloud_finding("crates/a/src/product.rs")),
        "{output}"
    );
    assert!(
        !output.contains("crates/a/src/fixture.rs"),
        "the test-only fixture is reported: {output}"
    );
}

/// Production wins. A test-only chain through `helpers.rs` loads `src/fixture.rs`, and the
/// library also loads it through `shared.rs` outside `src`, so production compiles it and the rule
/// reports the host in it.
#[test]
fn the_cloud_name_rule_reads_a_file_both_a_test_chain_and_production_load() {
    let scratch = Scratch::new("cloud-both-chains");
    scratch.stage(
        "crates/c/Cargo.toml",
        "[package]\nname = \"c\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    scratch.stage(
        "crates/c/src/lib.rs",
        "#[path = \"../shared.rs\"]\nmod shared;\n\n#[cfg(test)]\nmod tests;\n\n#[cfg(test)]\nmod fixture;\n",
    );
    scratch.stage(
        "crates/c/src/tests.rs",
        "#[path = \"../helpers.rs\"]\nmod helpers;\n",
    );
    scratch.stage(
        "crates/c/helpers.rs",
        "#[path = \"src/fixture.rs\"]\nmod fixture;\n",
    );
    scratch.stage(
        "crates/c/shared.rs",
        "#[path = \"src/fixture.rs\"]\nmod fixture;\n",
    );
    scratch.stage("crates/c/src/fixture.rs", PUBLIC_HOST);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    assert!(
        output.contains(&cloud_finding("crates/c/src/fixture.rs")),
        "{output}"
    );
}

/// The authority rule's file, which holds its list. A scratch repository with this file has the
/// list checked for stale entries.
const AUTHORITY_LIST: &str = "xtask/src/content/authority.rs";

#[test]
fn a_setting_that_turns_off_authority_validation_fails() {
    let scratch = Scratch::new("authority");
    scratch.write(".editorconfig", EDITORCONFIG);
    scratch.write(
        "suite/run.py",
        "credential = ClientSecretCredential(\n    disable_instance_discovery=True)\n",
    );
    scratch.write(
        "docs/sign-in.md",
        "```shell\nexport AZURE_CORE_INSTANCE_DISCOVERY=false\n```\n",
    );
    scratch.write(
        "suite/validated.py",
        "app = Client(instance_discovery=address, validate_authority=True)\n",
    );
    scratch.git(["add", "--all"]);

    for args in [&["lint-content"][..], &["lint", "--staged"]] {
        let output = scratch.xtask(args);
        let out = text(&output);
        assert_eq!(output.status.code(), Some(1), "{out}");
        assert!(out.contains("error: suite/run.py:2: "), "{out}");
        assert!(out.contains("error: docs/sign-in.md:2: "), "{out}");
        assert!(out.contains("authority validation"), "{out}");
        assert!(!out.contains("suite/validated.py"), "{out}");
    }
}

#[test]
fn a_listed_file_with_another_number_of_settings_fails() {
    let scratch = Scratch::new("authority-count");
    // The list allows one setting in the CLI guide.
    scratch.stage(AUTHORITY_LIST, "//! The list.\n");
    scratch.stage(
        "docs/cli.md",
        "```shell\nAZURE_CORE_INSTANCE_DISCOVERY=false\nAZURE_CORE_INSTANCE_DISCOVERY=false\n```\n",
    );
    let more = scratch.xtask(&["lint", "--staged"]);
    assert_eq!(more.status.code(), Some(1), "{}", text(&more));
    assert!(
        text(&more).contains("allows 1 setting in docs/cli.md, which has 2, at lines 2 and 3."),
        "{}",
        text(&more)
    );

    scratch.stage("docs/cli.md", "# CLI\n");
    let none = scratch.xtask(&["lint", "--staged"]);
    assert_eq!(none.status.code(), Some(1), "{}", text(&none));
    assert!(
        text(&none).contains("allows 1 setting in docs/cli.md, which has none. Remove the entry."),
        "{}",
        text(&none)
    );
}

#[test]
fn the_full_check_reports_a_listed_file_that_git_does_not_track() {
    let scratch = Scratch::new("authority-stale");
    scratch.stage(AUTHORITY_LIST, "//! The list.\n");

    let full = scratch.xtask(&["lint-content"]);
    assert_eq!(full.status.code(), Some(1), "{}", text(&full));
    assert!(
        text(&full).contains("names docs/getting-started.md, which Git doesn't track."),
        "{}",
        text(&full)
    );

    let staged = scratch.xtask(&["lint", "--staged"]);
    assert!(staged.status.success(), "{}", text(&staged));
}

/// A repository with a portal page, its script, and a page of documentation that shows one
/// portal picture.
fn portal_picture(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    scratch.stage("portal/shell.html", "<html></html>\n");
    scratch.stage("portal/dist/index.html", "<html></html>\n");
    scratch.stage("portal/launch.mjs", "// Starts azure-double.\n");
    scratch.stage("portal/scripts/shots.mjs", "import \"../launch.mjs\";\n");
    scratch.stage(
        "docs/portal.md",
        "# Portal\n\n![The overview](images/portal-overview.png)\n",
    );
    scratch.stage("docs/images/portal-overview.png", "a picture");
    scratch
}

#[test]
fn a_portal_picture_that_no_script_produces_fails() {
    let scratch = portal_picture("picture-uncovered");

    let full = scratch.xtask(&["lint-content"]);

    assert_eq!(full.status.code(), Some(1), "{}", text(&full));
    assert!(
        text(&full).contains(
            "error: docs/images/portal-overview.png:1: No script produces this portal picture. Add portal/screenshots/portal-overview.json"
        ),
        "{}",
        text(&full)
    );
}

#[test]
fn a_portal_picture_with_a_script_passes_even_when_it_is_out_of_date() {
    let scratch = portal_picture("picture-covered");
    scratch.stage(
        "portal/screenshots/portal-overview.json",
        "{\"file\":\"docs/images/portal-overview.png\",\"doc\":\"docs/portal.md\",\
         \"page\":\"index.html\",\"script\":\"portal/scripts/shots.mjs\",\
         \"fingerprint\":\"0\"}\n",
    );

    let full = scratch.xtask(&["lint-content"]);

    assert_eq!(full.status.code(), Some(0), "{}", text(&full));
}

#[test]
fn only_the_design_pictures_that_an_issue_tracks_may_be_uncovered() {
    let scratch = portal_picture("picture-marked-uncovered");
    scratch.stage(
        "portal/screenshots/portal-overview.json",
        "{\"file\":\"docs/images/portal-overview.png\",\"doc\":\"docs/portal.md\",\
         \"uncovered\":true}\n",
    );

    let refused = scratch.xtask(&["lint-content"]);

    let output = text(&refused);
    assert_eq!(refused.status.code(), Some(1), "{output}");
    assert!(
        output.contains("docs/images/portal-overview.png can't be uncovered"),
        "{output}"
    );

    let tracked = portal_picture("picture-tracked-uncovered");
    let picture = "docs/images/portal-catalog-graph-dark-1280.png";
    let page = "docs/design/portal-service-catalog.md";
    tracked.stage(picture, "a picture");
    tracked.stage(
        page,
        "![Graph](../images/portal-catalog-graph-dark-1280.png)\n",
    );
    tracked.stage(
        "portal/screenshots/portal-catalog-graph-dark-1280.json",
        &format!("{{\"file\":\"{picture}\",\"doc\":\"{page}\",\"uncovered\":true}}\n"),
    );
    tracked.stage(
        "portal/screenshots/portal-overview.json",
        "{\"file\":\"docs/images/portal-overview.png\",\"doc\":\"docs/portal.md\",\
         \"page\":\"index.html\",\"script\":\"portal/scripts/shots.mjs\"}\n",
    );

    let accepted = tracked.xtask(&["lint-content"]);

    assert_eq!(accepted.status.code(), Some(0), "{}", text(&accepted));
}

#[test]
fn a_portal_picture_taken_from_the_fixture_server_fails() {
    let scratch = portal_picture("picture-fixture");
    scratch.stage(
        "portal/tests/fixture-server.mjs",
        "// Answers for the server.\n",
    );
    scratch.stage(
        "portal/tests/harness.mjs",
        "import \"./fixture-server.mjs\";\n",
    );
    scratch.stage(
        "portal/scripts/shots.mjs",
        "import \"../launch.mjs\";\nimport \"../tests/harness.mjs\";\n",
    );
    scratch.stage(
        "portal/screenshots/portal-overview.json",
        "{\"file\":\"docs/images/portal-overview.png\",\"doc\":\"docs/portal.md\",\
         \"page\":\"index.html\",\"script\":\"portal/scripts/shots.mjs\"}\n",
    );

    let full = scratch.xtask(&["lint-content"]);

    let output = text(&full);
    assert_eq!(full.status.code(), Some(1), "{output}");
    assert!(
        output.contains("portal/scripts/shots.mjs loads portal/tests/fixture-server.mjs"),
        "{output}"
    );
}

#[test]
fn a_picture_record_must_name_a_page_of_documentation_that_shows_the_picture() {
    let scratch = portal_picture("picture-doc");
    scratch.stage("docs/other.md", "# Other\n");
    scratch.stage(
        "portal/screenshots/portal-overview.json",
        "{\"file\":\"docs/images/portal-overview.png\",\"doc\":\"docs/other.md\",\
         \"page\":\"index.html\",\"script\":\"portal/scripts/gone.mjs\"}\n",
    );

    let full = scratch.xtask(&["lint-content"]);

    let output = text(&full);
    assert_eq!(full.status.code(), Some(1), "{output}");
    assert!(
        output.contains("docs/other.md doesn't show docs/images/portal-overview.png"),
        "{output}"
    );
    assert!(
        output.contains("portal/scripts/gone.mjs isn't a tracked file"),
        "{output}"
    );
}

/// Stages a member of a `crates/*` workspace named `name`, whose manifest ends with
/// `dependencies`.
fn member(scratch: &Scratch, name: &str, dependencies: &str) {
    scratch.stage(
        &format!("crates/{name}/Cargo.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n{dependencies}"),
    );
}

/// A dependency line on the member `name`.
fn path_dependency(name: &str) -> String {
    format!("{name} = {{ path = \"../{name}\" }}\n")
}

#[test]
fn only_the_server_may_depend_on_resource_manager() {
    let scratch = Scratch::new("boundary-server");
    scratch.stage(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\nazure-double-arm = { path = \"crates/azure-double-arm\" }\n",
    );
    member(&scratch, "azure-double-arm", "");
    member(
        &scratch,
        "azure-double",
        &format!("[dependencies]\n{}", path_dependency("azure-double-arm")),
    );
    // A renamed development dependency counts too, as do an inherited, a build and a
    // platform dependency.
    member(
        &scratch,
        "azure-double-widgets",
        "[dev-dependencies]\nmanager = { package = \"azure-double-arm\", path = \"../azure-double-arm\" }\n",
    );
    member(
        &scratch,
        "azure-double-inherited",
        "[dependencies]\nazure-double-arm = { workspace = true }\n",
    );
    member(
        &scratch,
        "azure-double-build",
        &format!(
            "[build-dependencies]\n{}",
            path_dependency("azure-double-arm")
        ),
    );
    member(
        &scratch,
        "azure-double-platform",
        &format!(
            "[target.'cfg(windows)'.dependencies]\n{}",
            path_dependency("azure-double-arm")
        ),
    );

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for name in ["widgets", "inherited", "build", "platform"] {
        let finding = format!(
            "error: crates/azure-double-{name}/Cargo.toml:6: azure-double-{name} depends on azure-double-arm. Only azure-double, the server, may depend on it."
        );
        assert!(output.contains(&finding), "{finding}\n{output}");
    }
    assert!(
        output.contains("The tracked files break the content rules in 4 places."),
        "{output}"
    );
}

/// A route declaration with `method` and `path` on Resource Manager.
fn manager_route(method: &str, path: &str) -> String {
    format!(
        "routes! {{\n    pub enum ItemRoute<'a> on ResourceManager {{\n        #[route({method}, {path})]\n        Item = \"item\",\n    }}\n}}\n"
    )
}

const WIDGET: &str = "\"/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}\"";

#[test]
fn what_declares_no_resource_type_for_a_provider_is_allowed() {
    let scratch = Scratch::new("boundary-allowed");
    scratch.stage("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
    let shared = [
        "azure-double-ids",
        "azure-double-names",
        "azure-double-checks",
        "azure-double-tested",
    ];
    let dependencies: String = shared.map(path_dependency).concat();
    member(
        &scratch,
        "azure-double-arm",
        &format!("[dependencies]\n{dependencies}"),
    );
    for name in &shared[..3] {
        member(&scratch, name, "");
    }
    // A resource ID that code builds isn't a route.
    scratch.stage(
        "crates/azure-double-ids/src/lib.rs",
        "pub fn id(s: &str, g: &str, n: &str) -> String {\n    format!(\"/subscriptions/{s}/resourceGroups/{g}/providers/Microsoft.KeyVault/vaults/{n}\")\n}\n",
    );
    // Neither template has the form of a resource type in the table.
    scratch.stage(
        "crates/azure-double-names/src/lib.rs",
        &manager_route("PUT", &WIDGET.replace("{widgetName}", "{a}-{b}")),
    );
    scratch.stage(
        "crates/azure-double-checks/src/lib.rs",
        &manager_route(
            "POST",
            "\"/subscriptions/{subscriptionId}/providers/Contoso.Widgets/checkNameAvailability\"",
        ),
    );
    // Test code, and another crate's development dependencies, aren't followed.
    member(
        &scratch,
        "azure-double-tested",
        &format!(
            "[dev-dependencies]\n{}",
            path_dependency("azure-double-widgets")
        ),
    );
    let route = manager_route("GET", WIDGET);
    scratch.stage(
        "crates/azure-double-tested/src/lib.rs",
        &format!("#[cfg(test)]\nmod tests;\n\n#[cfg(test)]\nmod inline {{\n{route}}}\n"),
    );
    scratch.stage("crates/azure-double-tested/src/tests.rs", "mod fixtures;\n");
    scratch.stage("crates/azure-double-tested/src/tests/fixtures.rs", &route);
    member(&scratch, "azure-double-widgets", "");
    scratch.stage("crates/azure-double-widgets/src/lib.rs", &route);

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(0), "{output}");
}

#[test]
fn a_production_file_beside_its_test_double_is_read() {
    let scratch = Scratch::new("boundary-double");
    scratch.stage("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
    member(
        &scratch,
        "azure-double-arm",
        &format!(
            "[dependencies]\n{}",
            path_dependency("azure-double-widgets")
        ),
    );
    member(&scratch, "azure-double-widgets", "");
    scratch.stage(
        "crates/azure-double-widgets/src/lib.rs",
        "#[cfg(not(test))]\nmod routes;\n#[cfg(test)]\n#[path = \"fake.rs\"]\nmod routes;\n",
    );
    // The route's path is a constant.
    scratch.stage(
        "crates/azure-double-widgets/src/routes.rs",
        &format!(
            "const WIDGET: &str = {WIDGET};\n{}",
            manager_route("GET", "WIDGET")
        ),
    );
    scratch.stage(
        "crates/azure-double-widgets/src/fake.rs",
        &manager_route("GET", WIDGET),
    );

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:6: azure-double-arm depends on azure-double-widgets, whose route template at crates/azure-double-widgets/src/routes.rs:4 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 1 place.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}

#[test]
fn a_test_constant_does_not_replace_a_routes_path() {
    let scratch = Scratch::new("boundary-test-constant");
    scratch.stage("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
    member(
        &scratch,
        "azure-double-arm",
        &format!(
            "[dependencies]\n{}{}",
            path_dependency("azure-double-gadgets"),
            path_dependency("azure-double-widgets")
        ),
    );
    member(&scratch, "azure-double-gadgets", "");
    member(&scratch, "azure-double-widgets", "");
    let path = "const PATH: &str = \"/subscriptions/{subscriptionId}/providers/Microsoft.Example/widgets/{name}\";\n";
    let test_module = "#[cfg(test)]\nmod tests {\n    const PATH: &str = \"/healthz\";\n}\n";
    scratch.stage(
        "crates/azure-double-widgets/src/routes.rs",
        &format!("{path}{}{test_module}", manager_route("GET", "PATH")),
    );
    scratch.stage("crates/azure-double-gadgets/src/paths.rs", path);
    scratch.stage(
        "crates/azure-double-gadgets/src/routes.rs",
        &format!("use crate::paths::PATH;\n{}", manager_route("GET", "PATH")),
    );
    scratch.stage(
        "crates/azure-double-gadgets/src/store.rs",
        &format!("#[cfg(test)]\nconst PATH: &str = \"/healthz\";\n{test_module}"),
    );

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:6: azure-double-arm depends on azure-double-gadgets, whose route template at crates/azure-double-gadgets/src/routes.rs:4 declares a Resource Manager resource type.",
        "error: crates/azure-double-arm/Cargo.toml:7: azure-double-arm depends on azure-double-widgets, whose route template at crates/azure-double-widgets/src/routes.rs:4 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 2 places.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}

#[test]
fn resource_manager_may_not_depend_on_a_providers_crate() {
    let scratch = Scratch::new("boundary-provider");
    scratch.stage("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
    let dependencies: String = [
        "azure-double-provider",
        "azure-double-directory",
        "azure-double-widgets",
    ]
    .map(path_dependency)
    .concat();
    member(
        &scratch,
        "azure-double-arm",
        &format!("[dependencies]\n{dependencies}"),
    );
    member(&scratch, "azure-double-provider", "");
    // A shared crate may name resources' paths, and its tests may declare a route.
    member(
        &scratch,
        "azure-double-directory",
        &format!(
            "[dependencies]\n{}",
            path_dependency("azure-double-gadgets")
        ),
    );
    scratch.stage(
        "crates/azure-double-directory/src/lib.rs",
        "pub const SUBSCRIPTION: &str = \"/subscriptions/{subscriptionId}\";\n\n#[cfg(test)]\nmod tests;\n",
    );
    scratch.stage(
        "crates/azure-double-directory/src/tests.rs",
        "const WIDGETS: &str = \"/subscriptions/{subscriptionId}/providers/Contoso.Widgets/widgets\";\n",
    );
    member(&scratch, "azure-double-widgets", "");
    scratch.stage(
        "crates/azure-double-widgets/src/lib.rs",
        "routes! {\n    pub enum WidgetRoute<'a> on ResourceManager {\n        #[route(GET, \"/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Contoso.Widgets/widgets/{widgetName}\")]\n        Get { subscriptionId, resourceGroupName, widgetName } = \"widget-get\",\n    }\n}\n",
    );
    member(&scratch, "azure-double-gadgets", "");
    scratch.stage(
        "crates/azure-double-gadgets/src/routes.rs",
        "const ROUTE: Route = Route {\n    host: Host::ResourceManager,\n    method: Method::GET,\n    path: \"/subscriptions/{subscriptionId}/providers/Contoso.Gadgets/gadgets\",\n};\n",
    );

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:8: azure-double-arm depends on azure-double-widgets, whose route template at crates/azure-double-widgets/src/lib.rs:3 declares a Resource Manager resource type.",
        "error: crates/azure-double-arm/Cargo.toml:7: azure-double-arm depends, through azure-double-directory, on azure-double-gadgets, whose route template at crates/azure-double-gadgets/src/routes.rs:1 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 2 places.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}

/// A new workspace whose Resource Manager depends on each of `names`.
fn manager_depending_on(label: &str, names: &[&str]) -> Scratch {
    let scratch = Scratch::new(label);
    scratch.stage("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
    let dependencies: String = names.iter().copied().map(path_dependency).collect();
    member(
        &scratch,
        "azure-double-arm",
        &format!("[dependencies]\n{dependencies}"),
    );
    for name in names {
        member(&scratch, name, "");
    }
    scratch
}

#[test]
fn a_routes_path_is_read_from_the_constant_it_names() {
    let scratch = manager_depending_on(
        "boundary-named-constant",
        &["azure-double-gadgets", "azure-double-widgets"],
    );
    let widget = format!("pub const PATH: &str = {WIDGET};\n");
    let health = "pub const PATH: &str = \"/healthz\";\n";
    // `paths::PATH` is a resource type's path, though `probes` has a `PATH` too.
    for (file, text) in [
        (
            "lib.rs",
            "mod paths;\nmod probes;\nmod routes;\n".to_owned(),
        ),
        ("paths.rs", widget.clone()),
        ("probes.rs", health.to_owned()),
        (
            "routes.rs",
            format!("use crate::paths;\n{}", manager_route("GET", "paths::PATH")),
        ),
    ] {
        scratch.stage(&format!("crates/azure-double-widgets/src/{file}"), &text);
    }
    // `crate::health::PATH` isn't, though `widgets` has a resource type's `PATH`.
    for (file, text) in [
        (
            "lib.rs",
            "mod health;\nmod routes;\nmod widgets;\n".to_owned(),
        ),
        ("health.rs", health.to_owned()),
        ("routes.rs", manager_route("GET", "crate::health::PATH")),
        ("widgets.rs", widget),
    ] {
        scratch.stage(&format!("crates/azure-double-gadgets/src/{file}"), &text);
    }

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:7: azure-double-arm depends on azure-double-widgets, whose route template at crates/azure-double-widgets/src/routes.rs:4 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 1 place.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}

#[test]
fn an_associated_constant_belongs_to_the_type_that_its_impl_names() {
    let scratch = manager_depending_on("boundary-impl-type", &["azure-double-widgets"]);
    // Each module declares a `Paths`, and holds the `impl` of the other module's one.
    for (file, text) in [
        (
            "lib.rs",
            "mod health;\nmod routes;\nmod widgets;\n".to_owned(),
        ),
        (
            "health.rs",
            format!(
                "use crate::widgets::Paths as Widgets;\npub struct Paths;\nimpl Widgets {{\n    pub const PATH: &str = {WIDGET};\n}}\n"
            ),
        ),
        (
            "widgets.rs",
            "pub struct Paths;\nimpl crate::health::Paths {\n    pub const PATH: &str = \"/healthz\";\n}\n"
                .to_owned(),
        ),
        (
            "routes.rs",
            manager_route("GET", "crate::widgets::Paths::PATH"),
        ),
    ] {
        scratch.stage(&format!("crates/azure-double-widgets/src/{file}"), &text);
    }

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:6: azure-double-arm depends on azure-double-widgets, whose route template at crates/azure-double-widgets/src/routes.rs:3 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 1 place.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}

#[test]
fn an_inherent_constant_wins_over_a_trait_implementations() {
    let scratch = manager_depending_on("boundary-inherent", &["azure-double-widgets"]);
    // The private trait's `impl` comes first, and `Paths::PATH` still names the inherent constant.
    for (file, text) in [
        ("lib.rs", "mod paths;\nmod routes;\n".to_owned()),
        (
            "paths.rs",
            format!(
                "pub struct Paths;\ntrait Probe {{\n    const PATH: &str;\n}}\nimpl Probe for Paths {{\n    const PATH: &str = \"/healthz\";\n}}\nimpl Paths {{\n    pub const PATH: &str = {WIDGET};\n}}\n"
            ),
        ),
        (
            "routes.rs",
            manager_route("GET", "crate::paths::Paths::PATH"),
        ),
    ] {
        scratch.stage(&format!("crates/azure-double-widgets/src/{file}"), &text);
    }

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:6: azure-double-arm depends on azure-double-widgets, whose route template at crates/azure-double-widgets/src/routes.rs:3 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 1 place.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}

#[test]
fn a_route_file_that_production_loads_through_an_outside_file_is_read() {
    let scratch = manager_depending_on("boundary-outside", &["azure-double-widgets"]);
    for (file, text) in [
        (
            "src/lib.rs",
            "#[path = \"../wiring.rs\"]\nmod wiring;\n#[cfg(test)]\n#[path = \"routes.rs\"]\nmod direct;\n"
                .to_owned(),
        ),
        ("wiring.rs", "#[path = \"src/routes.rs\"]\nmod routes;\n".to_owned()),
        ("src/routes.rs", manager_route("GET", WIDGET)),
    ] {
        scratch.stage(&format!("crates/azure-double-widgets/{file}"), &text);
    }

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:6: azure-double-arm depends on azure-double-widgets, whose route template at crates/azure-double-widgets/src/routes.rs:3 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 1 place.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}

#[test]
fn a_collection_counts_only_when_its_method_is_get() {
    let scratch = manager_depending_on(
        "boundary-collection",
        &["azure-double-actions", "azure-double-lists"],
    );
    let route = |method: &str, path: &str| {
        format!(
            "const ROUTE: Route = Route {{\n    method: {method},\n    host: Host::ResourceManager,\n    path: \"/subscriptions/{{subscriptionId}}/providers/Contoso.Widgets/{path}\",\n}};\n"
        )
    };
    scratch.stage(
        "crates/azure-double-actions/src/lib.rs",
        &format!(
            "const ACT: Method = Method::POST;\n{}{}",
            route("ACT", "checkNameAvailability"),
            route("verb()", "widgets")
        ),
    );
    scratch.stage(
        "crates/azure-double-lists/src/lib.rs",
        &format!(
            "const LIST: Method = Method::GET;\n{}",
            route("LIST", "widgets")
        ),
    );

    let tree = scratch.xtask(&["lint-content"]);

    let output = text(&tree);
    assert_eq!(tree.status.code(), Some(1), "{output}");
    for finding in [
        "error: crates/azure-double-arm/Cargo.toml:7: azure-double-arm depends on azure-double-lists, whose route template at crates/azure-double-lists/src/lib.rs:2 declares a Resource Manager resource type.",
        "The tracked files break the content rules in 1 place.",
    ] {
        assert!(output.contains(finding), "{finding}\n{output}");
    }
}
