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
