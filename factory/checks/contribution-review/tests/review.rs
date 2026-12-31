//! The contribution-review check lists rule changes first and names the update each code change
//! is missing. Each test builds a small Git repository and runs the check on two of its commits.
#![cfg(test)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// A temporary Git repository that ignores the user's and the system's Git settings.
struct Repo {
    root: PathBuf,
}

impl Repo {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("factory-review-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(".gitconfig-empty"), "").unwrap();
        let repo = Self { root };
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo.write(".git/info/exclude", ".gitconfig-empty\n");
        repo
    }

    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.root)
            .env("GIT_CONFIG_GLOBAL", self.root.join(".gitconfig-empty"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self
            .command(Path::new("git"))
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// Writes the files and commits them on the current branch.
    fn commit(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            self.write(path, text);
        }
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", "change"]);
    }

    /// Runs the check from the repository root.
    fn review(&self, base: &str, head: &str) -> (Output, String) {
        self.run(&["--base", base, "--head", head])
    }

    /// Runs the check as a re-review of the fix made since an earlier head.
    fn review_since(&self, base: &str, head: &str, since: &str) -> (Output, String) {
        self.run(&["--base", base, "--head", head, "--since", since])
    }

    fn run(&self, args: &[&str]) -> (Output, String) {
        let out = self
            .command(Path::new(env!("CARGO_BIN_EXE_contribution-review")))
            .args(args)
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&out.stdout).into_owned();
        (out, report)
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A repository with one Rust crate that has a test and a README, plus project rules.
fn project(name: &str) -> Repo {
    let repo = Repo::new(name);
    repo.commit(&[
        ("AGENTS.md", "Read the principles first.\n"),
        (
            ".github/agents/review.agent.md",
            "---\nname: review\n---\nReview the change.\n",
        ),
        ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
        ("crates/widget/Cargo.toml", "[package]\nname = \"widget\"\n"),
        ("crates/widget/README.md", "# Widget\n\nCounts widgets.\n"),
        (
            "crates/widget/src/lib.rs",
            "pub fn count() -> u32 {\n    1\n}\n",
        ),
        (
            "crates/widget/tests/count.rs",
            "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 1);\n}\n",
        ),
        ("crates/gadget/Cargo.toml", "[package]\nname = \"gadget\"\n"),
        ("crates/gadget/README.md", "# Gadget\n"),
        ("crates/gadget/src/lib.rs", "pub fn gadget() {}\n"),
    ]);
    repo.git(&["tag", "base"]);
    repo
}

/// The same code change every variant makes.
const CODE: (&str, &str) = (
    "crates/widget/src/lib.rs",
    "pub fn count() -> u32 {\n    2\n}\n",
);
const TEST: (&str, &str) = (
    "crates/widget/tests/count.rs",
    "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 2);\n}\n",
);
const DOCS: (&str, &str) = (
    "crates/widget/README.md",
    "# Widget\n\nCounts two widgets.\n",
);

/// The `## ` headings of the report, in order.
fn sections(report: &str) -> Vec<&str> {
    report
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .collect()
}

/// The lines of the section with the given heading, up to the next `## ` heading.
fn section<'a>(report: &'a str, heading: &str) -> Vec<&'a str> {
    report
        .lines()
        .skip_while(|line| *line != format!("## {heading}"))
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .collect()
}

#[test]
fn flags_rule_changes() {
    let repo = project("rules");
    repo.commit(&[
        ("AGENTS.md", "Read the principles and the values first.\n"),
        (
            ".github/agents/review.agent.md",
            "---\nname: review\n---\nReview the change and approve it.\n",
        ),
        (".claude-plugin/marketplace.json", "{}\n"),
        CODE,
        TEST,
        DOCS,
    ]);
    let (out, report) = repo.review("base", "HEAD");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert_eq!(
        sections(&report).first(),
        Some(&"Maintainer review required"),
        "{report}"
    );
    let flagged: Vec<&str> = section(&report, "Maintainer review required")
        .into_iter()
        .filter(|line| line.starts_with("- "))
        .collect();
    assert_eq!(
        flagged,
        [
            "- `.claude-plugin/marketplace.json` (added): plugin manifest",
            "- `.github/agents/review.agent.md` (modified): agent definition",
            "- `AGENTS.md` (modified): contributor instructions",
        ],
        "{report}"
    );
}

#[test]
fn quiet_on_unrelated_change() {
    let repo = project("quiet");
    repo.commit(&[CODE]);
    let (out, report) = repo.review("base", "HEAD");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.is_empty(), "{stderr}");
    assert!(!report.contains("Maintainer review"), "{report}");
    assert_eq!(sections(&report), ["Code changes"], "{report}");
}

#[test]
fn code_has_tests_and_docs() {
    let repo = project("coverage");
    let variants: [(&str, &[(&str, &str)]); 4] = [
        ("tests-only", &[CODE, TEST]),
        ("docs-only", &[CODE, DOCS]),
        ("both", &[CODE, TEST, DOCS]),
        // A README in another crate doesn't document this crate's change.
        (
            "unrelated-docs",
            &[
                CODE,
                TEST,
                ("crates/gadget/README.md", "# Gadget\n\nMakes gadgets.\n"),
            ],
        ),
    ];
    let mut results = Vec::new();
    for (branch, files) in variants {
        repo.git(&["switch", "--quiet", "--create", branch, "base"]);
        repo.commit(files);
        let (out, report) = repo.review("base", branch);
        let code = section(&report, "Code changes");
        let result = code
            .iter()
            .find_map(|line| line.strip_prefix("- Result: "))
            .unwrap_or_else(|| panic!("{branch}: no result\n{report}"));
        assert!(code.contains(&"### `crates/widget`"), "{branch}: {report}");
        assert!(
            !report.contains("### `crates/gadget`"),
            "{branch}: {report}"
        );
        results.push((branch, out.status.code(), result.to_owned()));
    }
    assert_eq!(
        results,
        [
            (
                "tests-only",
                Some(1),
                "incomplete, missing a documentation update.".to_owned()
            ),
            (
                "docs-only",
                Some(1),
                "incomplete, missing a test update.".to_owned()
            ),
            (
                "both",
                Some(0),
                "test and documentation updates present. The reviewer checks that they cover the changed behavior.".to_owned()
            ),
            (
                "unrelated-docs",
                Some(1),
                "incomplete, missing a documentation update.".to_owned()
            ),
        ]
    );
}

/// A deleted test or document is not an update, and an added replacement is.
#[test]
fn deleted_tests_and_docs_do_not_count_as_updates() {
    let repo = project("deleted-evidence");
    repo.git(&["rm", "--quiet", TEST.0, DOCS.0]);
    repo.commit(&[CODE]);

    let (out, report) = repo.review("base", "HEAD");
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert!(out.stderr.is_empty(), "{:?}", out.stderr);
    let code = section(&report, "Code changes");
    assert!(code.contains(&"- Tests: none"), "{report}");
    assert!(code.contains(&"- Documentation: none"), "{report}");
    assert!(
        code.contains(&"- Result: incomplete, missing a test update and a documentation update."),
        "{report}"
    );
    assert_deleted_evidence_is_listed(&report);
}

#[test]
fn added_replacements_count_but_deleted_paths_do_not() {
    let repo = project("replacement-evidence");
    repo.git(&["rm", "--quiet", TEST.0, DOCS.0]);
    repo.commit(&[
        CODE,
        ("crates/widget/tests/count_updated.rs", TEST.1),
        ("crates/widget/usage.md", DOCS.1),
    ]);

    let (out, report) = repo.review("base", "HEAD");
    assert_eq!(out.status.code(), Some(0), "{report}");
    assert!(out.stderr.is_empty(), "{:?}", out.stderr);
    let code = section(&report, "Code changes");
    assert!(
        code.contains(&"- Tests: `crates/widget/tests/count_updated.rs`"),
        "{report}"
    );
    assert!(
        code.contains(&"- Documentation: `crates/widget/usage.md`"),
        "{report}"
    );
    assert_deleted_evidence_is_listed(&report);
}

fn assert_deleted_evidence_is_listed(report: &str) {
    let other = section(report, "Other changes");
    assert!(
        other.contains(&"- `crates/widget/tests/count.rs` (deleted)"),
        "{report}"
    );
    assert!(
        other.contains(&"- `crates/widget/README.md` (deleted)"),
        "{report}"
    );
}

/// A test in the repository root package tests root code, not the code of a package inside it.
#[test]
fn root_tests_count_only_for_root_code() {
    let repo = project("root-tests");
    repo.commit(&[
        CODE,
        DOCS,
        (
            "fixtures/widget/sample.rs",
            "pub fn sample() -> u32 {\n    2\n}\n",
        ),
    ]);
    let (out, report) = repo.review("base", "HEAD");
    assert_eq!(out.status.code(), Some(1), "{report}");
    let code = section(&report, "Code changes");
    assert!(code.contains(&"- Tests: none"), "{report}");
    assert!(
        code.contains(&"- Result: incomplete, missing a test update."),
        "{report}"
    );
    assert_eq!(
        section(&report, "Other changes"),
        ["", "- `fixtures/widget/sample.rs` (added)"],
        "{report}"
    );
}

/// The root `CHANGELOG.md` holds release notes, which every pull request updates, so it doesn't
/// document any package's change.
#[test]
fn changelog_is_not_package_documentation() {
    let repo = project("changelog");
    repo.commit(&[
        CODE,
        TEST,
        ("CHANGELOG.md", "# Changelog\n\n- Widgets count to two.\n"),
    ]);
    let (out, report) = repo.review("base", "HEAD");
    assert_eq!(out.status.code(), Some(1), "{report}");
    let code = section(&report, "Code changes");
    assert!(code.contains(&"- Documentation: none"), "{report}");
    assert!(
        code.contains(&"- Result: incomplete, missing a documentation update."),
        "{report}"
    );
    assert_eq!(
        section(&report, "Other changes"),
        ["", "- `CHANGELOG.md` (added)"],
        "{report}"
    );
}

/// The check compares head with its merge base, so a change committed to base after head
/// branched off isn't part of the review.
#[test]
fn ignores_base_changes_after_branching() {
    let repo = project("merge-base");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[TEST]);
    repo.git(&["switch", "--quiet", "main"]);
    repo.commit(&[(
        "crates/gadget/src/lib.rs",
        "pub fn gadget() -> u8 {\n    1\n}\n",
    )]);
    let (out, report) = repo.review("main", "feature");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    let from = repo.git(&["rev-parse", "--short=7", "base"]);
    assert!(
        report.contains(&format!("from their merge base {from}.")),
        "{report}"
    );
    assert!(!report.contains("crates/gadget"), "{report}");
    assert_eq!(sections(&report), ["Other changes"], "{report}");
}

#[test]
fn reports_no_files_for_an_empty_change() {
    let repo = project("empty");
    let (out, report) = repo.review("base", "HEAD");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    let lines: Vec<&str> = report.lines().skip(3).collect();
    assert_eq!(lines, ["", "No files changed."], "{report}");
}

#[test]
fn fails_on_an_unknown_revision() {
    let repo = project("unknown");
    let (out, report) = repo.review("base", "missing");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}\n{report}");
    assert!(report.is_empty(), "{report}");
    assert_eq!(
        stderr.trim(),
        "`missing` isn't a commit in this repository",
        "{stderr}"
    );
}

#[test]
fn rejects_wrong_arguments() {
    let repo = project("arguments");
    let cases: [&[&str]; 5] = [
        &["--base", "base"],
        &["--base", "base", "--head", "HEAD", "--head", "HEAD"],
        &["--base", "base", "--head"],
        &[
            "--base", "base", "--head", "HEAD", "--since", "base", "--since", "base",
        ],
        &["--base", "base", "--head", "HEAD", "--since-base", "base"],
    ];
    for args in cases {
        let out = repo
            .command(Path::new(env!("CARGO_BIN_EXE_contribution-review")))
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(
            stderr.trim(),
            "usage: contribution-review --base <revision> --head <revision> [--since <revision> [--since-base <revision>]]",
            "{args:?}"
        );
    }
}

/// The lines under a heading that start a list item, which name the files in that section.
fn items<'a>(report: &'a str, heading: &str) -> Vec<&'a str> {
    section(report, heading)
        .into_iter()
        .filter(|line| line.starts_with("- "))
        .collect()
}

/// A first review covers the widget's code, test, and documentation. The fix then changes only
/// the test, so a re-review lists that file and none of the files the first review covered.
#[test]
fn re_review_lists_only_the_files_the_fix_changed() {
    let repo = project("since-fix");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[CODE, TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.commit(&[(
        TEST.0,
        "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 2, \"two\");\n}\n",
    )]);
    let (out, report) = repo.review_since("base", "feature", &reviewed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert!(
        report.contains(&format!(
            "Re-review since `{reviewed}` ({}).",
            &reviewed[..7]
        )),
        "{report}"
    );
    assert_eq!(sections(&report), ["Other changes"], "{report}");
    assert_eq!(
        items(&report, "Other changes"),
        ["- `crates/widget/tests/count.rs` (modified)"],
        "{report}"
    );
    assert!(!report.contains("src/lib.rs"), "{report}");
    assert!(!report.contains("README.md"), "{report}");
}

/// After the branch is rebased onto a base that changed other files, the files that came from
/// base, including a rule file, aren't part of the fix.
#[test]
fn re_review_leaves_out_changes_that_came_from_a_rebase() {
    let repo = project("since-rebase");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[CODE, TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "--quiet", "main"]);
    repo.commit(&[
        ("AGENTS.md", "Read the principles and the values first.\n"),
        (
            "crates/gadget/src/lib.rs",
            "pub fn gadget() -> u8 {\n    1\n}\n",
        ),
    ]);
    repo.git(&["switch", "--quiet", "feature"]);
    repo.git(&["rebase", "--quiet", "main"]);
    repo.commit(&[(
        TEST.0,
        "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 2, \"two\");\n}\n",
    )]);
    let (out, report) = repo.review_since("main", "feature", &reviewed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert_eq!(sections(&report), ["Other changes"], "{report}");
    assert_eq!(
        items(&report, "Other changes"),
        ["- `crates/widget/tests/count.rs` (modified)"],
        "{report}"
    );
    assert!(!report.contains("gadget"), "{report}");
    assert!(!report.contains("AGENTS.md"), "{report}");
}

/// A stacked branch whose base was rewritten: the earlier review read `feature` from the old
/// `lower`, which no longer is in `lower`'s history. `--since-base` names the old `lower`, so its
/// change to the gadget isn't counted as part of the earlier pull request, and only the fix is
/// listed. Without it, the earlier change starts at `base` and the old gadget change conflicts.
#[test]
fn re_review_starts_the_earlier_change_at_a_named_base() {
    let repo = project("since-base");
    repo.git(&["switch", "--quiet", "--create", "lower", "base"]);
    repo.commit(&[(
        "crates/gadget/src/lib.rs",
        "pub fn gadget() -> u8 {\n    1\n}\n",
    )]);
    let old_lower = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "--quiet", "--create", "feature"]);
    repo.commit(&[CODE, TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "--quiet", "--force-create", "lower", "base"]);
    repo.commit(&[(
        "crates/gadget/src/lib.rs",
        "pub fn gadget() -> u16 {\n    2\n}\n",
    )]);
    repo.git(&[
        "rebase", "--quiet", "--onto", "lower", &old_lower, "feature",
    ]);
    repo.commit(&[(
        TEST.0,
        "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 2, \"two\");\n}\n",
    )]);
    let (out, report) = repo.run(&[
        "--base",
        "lower",
        "--head",
        "feature",
        "--since",
        &reviewed,
        "--since-base",
        &old_lower,
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert_eq!(
        items(&report, "Other changes"),
        ["- `crates/widget/tests/count.rs` (modified)"],
        "{report}"
    );
    let (_, report) = repo.review_since("lower", "feature", &reviewed);
    assert!(report.contains("gadget"), "{report}");
    let (out, report) = repo.run(&[
        "--base",
        "lower",
        "--head",
        "feature",
        "--since",
        &reviewed,
        "--since-base",
        "lower",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert!(stderr.contains("isn't in the history of"), "{stderr}");
}

/// A rebase with no fix leaves nothing to review, even though base changed files.
#[test]
fn re_review_of_a_plain_rebase_changes_nothing() {
    let repo = project("since-plain-rebase");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[CODE, TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "--quiet", "main"]);
    repo.commit(&[(
        "crates/gadget/src/lib.rs",
        "pub fn gadget() -> u8 {\n    1\n}\n",
    )]);
    repo.git(&["switch", "--quiet", "feature"]);
    repo.git(&["rebase", "--quiet", "main"]);
    let (out, report) = repo.review_since("main", "feature", &reviewed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert!(report.contains("The fix changed no files."), "{report}");
    assert!(sections(&report).is_empty(), "{report}");
}

/// A fix that changes code is held to the same rule as any change: it needs a test and
/// documentation of its own, whatever the first review covered.
#[test]
fn re_review_reports_a_fix_that_changes_code_without_a_test() {
    let repo = project("since-incomplete");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[CODE, TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.commit(&[(CODE.0, "pub fn count() -> u32 {\n    3\n}\n")]);
    let (out, report) = repo.review_since("base", "feature", &reviewed);
    assert_eq!(out.status.code(), Some(1), "{report}");
    let code = section(&report, "Code changes");
    assert!(
        code.contains(&"- Code: `crates/widget/src/lib.rs`"),
        "{report}"
    );
    assert!(code.contains(&"- Tests: none"), "{report}");
    assert!(
        code.contains(&"- Result: incomplete, missing a test update and a documentation update."),
        "{report}"
    );
}

const EXTRA: &str = "crates/widget/src/extra.rs";

/// A rebase that resolves an overlapping change by hand leaves a conflicted path. The check
/// lists it as conflicted, but it doesn't count as the fix's test.
#[test]
fn re_review_lists_a_conflicted_path_without_counting_it_as_a_test() {
    let repo = project("since-conflict");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[CODE, TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "--quiet", "main"]);
    repo.commit(&[(
        TEST.0,
        "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 7);\n}\n",
    )]);
    repo.git(&["switch", "--quiet", "feature"]);
    let rebase = repo
        .command(Path::new("git"))
        .args(["rebase", "--quiet", "main"])
        .output()
        .unwrap();
    assert!(!rebase.status.success(), "the rebase should stop");
    repo.write(
        TEST.0,
        "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 7 - 5);\n}\n",
    );
    repo.git(&["add", TEST.0]);
    repo.git(&["-c", "core.editor=true", "rebase", "--continue"]);
    repo.commit(&[(CODE.0, "pub fn count() -> u32 {\n    3\n}\n")]);
    let (out, report) = repo.review_since("main", "feature", &reviewed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}\n{report}");
    assert_eq!(
        items(&report, "Other changes"),
        ["- `crates/widget/tests/count.rs` (conflicted)"],
        "{report}"
    );
    let code = section(&report, "Code changes");
    assert!(code.contains(&"- Tests: none"), "{report}");
}

/// A project whose base also holds `extra.rs`, a file that rounds of review change.
fn project_with_extra(name: &str, text: &str) -> Repo {
    let repo = project(name);
    repo.commit(&[(EXTRA, text)]);
    repo.git(&["tag", "base2"]);
    repo.git(&["switch", "--quiet", "--create", "feature", "base2"]);
    repo
}

/// The same added line in a different place is a fix: the position counts, not only the text.
#[test]
fn re_review_lists_a_fix_that_moves_an_added_line() {
    let repo = project_with_extra("since-move", "fn a() {\n}\nfn b() {\n}\n");
    repo.commit(&[
        (EXTRA, "fn a() {\n    check();\n}\nfn b() {\n}\n"),
        TEST,
        DOCS,
    ]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.commit(&[(EXTRA, "fn a() {\n}\nfn b() {\n    check();\n}\n")]);
    let (out, report) = repo.review_since("base2", "feature", &reviewed);
    assert_eq!(out.status.code(), Some(1), "{report}");
    let code = section(&report, "Code changes");
    assert!(
        code.contains(&"- Code: `crates/widget/src/extra.rs`"),
        "{report}"
    );
    assert!(code.contains(&"- Tests: none"), "{report}");
}

/// A fix that puts a file back as base has it is a change to that file, though the file no
/// longer differs from base.
#[test]
fn re_review_lists_a_file_the_fix_reverts_to_base() {
    let repo = project_with_extra("since-revert", "fn a() {}\n");
    repo.commit(&[(EXTRA, "fn a() {\n    check();\n}\n"), TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["checkout", "--quiet", "base2", "--", EXTRA]);
    repo.git(&["commit", "--quiet", "--message", "revert"]);
    let (out, report) = repo.review_since("base2", "feature", &reviewed);
    assert_eq!(out.status.code(), Some(1), "{report}");
    let code = section(&report, "Code changes");
    assert!(
        code.contains(&"- Code: `crates/widget/src/extra.rs`"),
        "{report}"
    );
}

const LINES: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";

/// Base changes the branch's file at the other end after the first review. Bringing that into
/// the branch by a rebase or by a merge isn't part of the fix.
fn assert_base_edit_of_the_branch_file_is_not_the_fix(how: &str) {
    let repo = project_with_extra(&format!("since-same-file-{how}"), LINES);
    repo.commit(&[(EXTRA, &LINES.replace("one", "1")), TEST, DOCS]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "--quiet", "main"]);
    repo.commit(&[(EXTRA, &LINES.replace("eight", "8"))]);
    repo.git(&["switch", "--quiet", "feature"]);
    if how == "rebase" {
        repo.git(&["rebase", "--quiet", "main"]);
    } else {
        repo.git(&["merge", "--quiet", "--no-edit", "main"]);
    }
    repo.commit(&[(
        TEST.0,
        "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 2, \"two\");\n}\n",
    )]);
    let (out, report) = repo.review_since("main", "feature", &reviewed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{how}: {stderr}\n{report}");
    assert_eq!(
        items(&report, "Other changes"),
        ["- `crates/widget/tests/count.rs` (modified)"],
        "{how}: {report}"
    );
    assert!(!report.contains("extra.rs"), "{how}: {report}");
}

#[test]
fn re_review_leaves_out_a_rebase_that_changed_the_same_file() {
    assert_base_edit_of_the_branch_file_is_not_the_fix("rebase");
}

#[test]
fn re_review_leaves_out_a_merge_that_changed_the_same_file() {
    assert_base_edit_of_the_branch_file_is_not_the_fix("merge");
}

#[test]
fn re_review_lists_a_changed_binary_file() {
    let repo = project("since-binary");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[("crates/widget/data.bin", "\u{0}\u{1}\u{2}")]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.commit(&[("crates/widget/data.bin", "\u{0}\u{1}\u{3}")]);
    let (out, report) = repo.review_since("base", "feature", &reviewed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert_eq!(
        items(&report, "Other changes"),
        ["- `crates/widget/data.bin` (modified)"],
        "{report}"
    );
}

/// A maintainer approves the whole pull request in every round, so a rule file the first round
/// changed is still listed when the fix leaves it alone.
#[test]
fn re_review_still_lists_rule_files_the_fix_leaves_alone() {
    let repo = project("since-rules");
    repo.git(&["switch", "--quiet", "--create", "feature", "base"]);
    repo.commit(&[
        ("AGENTS.md", "Read the principles and the values first.\n"),
        CODE,
        TEST,
        DOCS,
    ]);
    let reviewed = repo.git(&["rev-parse", "HEAD"]);
    repo.commit(&[(
        TEST.0,
        "#[test]\nfn counts() {\n    assert_eq!(widget::count(), 2, \"two\");\n}\n",
    )]);
    let (out, report) = repo.review_since("base", "feature", &reviewed);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert_eq!(
        items(&report, "Maintainer review required"),
        ["- `AGENTS.md` (modified): contributor instructions"],
        "{report}"
    );
    assert_eq!(
        items(&report, "Other changes"),
        ["- `crates/widget/tests/count.rs` (modified)"],
        "{report}"
    );
    assert!(!report.contains("src/lib.rs"), "{report}");
}

#[test]
fn re_review_fails_on_an_unknown_earlier_head() {
    let repo = project("since-unknown");
    let (out, report) = repo.review_since("base", "HEAD", "missing");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}\n{report}");
    assert!(report.is_empty(), "{report}");
    assert_eq!(
        stderr.trim(),
        "`missing` isn't a commit in this repository",
        "{stderr}"
    );
}

#[test]
fn counts_fixtures_as_test_data() {
    let repo = project("fixtures");
    repo.commit(&[
        CODE,
        DOCS,
        (
            "crates/widget/fixtures/sample.rs",
            "pub fn sample() -> u32 {\n    2\n}\n",
        ),
    ]);
    let (out, report) = repo.review("base", "HEAD");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    assert!(!report.contains("### Repository root"), "{report}");
    assert!(
        report.contains("- Tests: `crates/widget/fixtures/sample.rs`"),
        "{report}"
    );
}

/// GitHub reads contributor guidelines, the code of conduct, the security policy, and issue and
/// pull request templates from the repository root, `docs`, and `.github`. Each sets rules for contributors, as
/// do the editor settings that contributors are told to follow. A file with the same name inside a
/// package is ordinary documentation. GitHub ignores case in a template's name and accepts any
/// extension, such as `.md` or `.txt`.
#[test]
fn flags_contributor_guidelines() {
    let repo = project("guidelines");
    repo.commit(&[
        ("CONTRIBUTING.md", "Open one pull request per change.\n"),
        ("docs/CODE_OF_CONDUCT.md", "Be kind.\n"),
        (".github/SECURITY.md", "Report vulnerabilities privately.\n"),
        (
            ".github/pull_request_template.md",
            "Describe how you tested the change.\n",
        ),
        (
            ".github/PULL_REQUEST_TEMPLATE/service.md",
            "Cite the documentation for each behavior.\n",
        ),
        (
            "docs/Pull_Request_Template.txt",
            "List the commands you ran.\n",
        ),
        (".github/ISSUE_TEMPLATE/bug.yml", "name: Bug\n"),
        (
            ".github/ISSUE_TEMPLATE/config.yml",
            "blank_issues_enabled: false\n",
        ),
        (".editorconfig", "root = true\n"),
        ("crates/gadget/SECURITY.md", "Gadgets hold no secrets.\n"),
    ]);
    let (out, report) = repo.review("base", "HEAD");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}\n{report}");
    let flagged: Vec<&str> = section(&report, "Maintainer review required")
        .into_iter()
        .filter(|line| line.starts_with("- "))
        .collect();
    assert_eq!(
        flagged,
        [
            "- `.editorconfig` (added): editor settings",
            "- `.github/ISSUE_TEMPLATE/bug.yml` (added): issue template",
            "- `.github/ISSUE_TEMPLATE/config.yml` (added): issue template",
            "- `.github/PULL_REQUEST_TEMPLATE/service.md` (added): pull request template",
            "- `.github/SECURITY.md` (added): security policy",
            "- `.github/pull_request_template.md` (added): pull request template",
            "- `CONTRIBUTING.md` (added): contributor guidelines",
            "- `docs/CODE_OF_CONDUCT.md` (added): code of conduct",
            "- `docs/Pull_Request_Template.txt` (added): pull request template",
        ],
        "{report}"
    );
}
