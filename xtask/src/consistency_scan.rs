//! Finds code that does one job in several ways, for the weekly consistency
//! scan, and with `--file-issues` opens one decision issue for each new
//! finding.
//!
//! The scan is deterministic: each rule in [`RULES`] names a job from the
//! building blocks catalog in `docs/architecture.md` and the literal code that
//! does it. A rule covers only code, build, or test infrastructure where the
//! ways behave differently or invite a bug, and where choosing one way needs a
//! maintainer. Documentation that repeats a fact, and wording or style, are
//! never a rule: the change that edits the fact updates its documentation in
//! review. No rule proposes a check that compares file text; a guard is a
//! behavior test or a code-analysis lint.
//!
//! An issue carries a hidden marker with its rule's name. The scan never opens
//! a second issue for a marker that any issue labeled `audit` holds, open or
//! closed, so a maintainer who closes an issue has decided it, and the scan
//! doesn't raise it again.

use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::{succeeded, workspace_root};

const USAGE: &str = "Usage: cargo xtask consistency-scan [--file-issues]";

/// The repository that links and issues name when `GITHUB_REPOSITORY` is
/// unset.
const DEFAULT_REPOSITORY: &str = "Azure/double";

const LABELS: [&str; 2] = ["audit", "needs human decision"];

/// One job that the code does in several ways, and how to find each way.
#[derive(Debug)]
pub(crate) struct Rule {
    /// The name in the issue's marker, which never changes once an issue
    /// holds it.
    pub(crate) name: &'static str,
    /// The job, as a phrase that follows "Choose one way to".
    pub(crate) job: &'static str,
    /// Literal text that marks a place doing the job.
    pub(crate) patterns: &'static [&'static str],
    /// Whether the rule reads a file, by its path from the repository root.
    pub(crate) covers: fn(&str) -> bool,
    /// The issue that already asks a maintainer to choose, if any.
    pub(crate) tracked: Option<u32>,
    /// How the ways differ in behavior, or which bug they invite.
    pub(crate) why: &'static str,
    /// What option A, one home for the job, changes.
    pub(crate) home: &'static str,
}

pub(crate) const RULES: [Rule; 3] = [
    Rule {
        name: "json-response",
        job: "build a JSON response",
        patterns: &["fn json_response("],
        covers: |path| rust_source(path) && !test_code(path),
        tracked: None,
        why: "Each copy chooses its own headers, so the fakes answer with different cache and \
              content headers for the same kind of response. A header fix in one copy doesn't \
              reach the others, and a new fake copied from one inherits its headers.",
        home: "Add one JSON response function to `azure-double-provider` that takes the headers \
               a fake adds, and call it from each fake.",
    },
    Rule {
        name: "azure-error-body",
        job: "build an Azure error body",
        patterns: &["\"error\":{", "\"error\": {"],
        covers: |path| rust_source(path) && !test_code(path),
        tracked: None,
        why: "Each place writes the `code` and `message` fields by hand, so a body can leave out \
              its message or spell a field another way, and a client sees a different error \
              shape from one fake to the next.",
        home: "Add one error body type with a code, a message, and an optional inner error to \
               `azure-double-provider`, and build every Azure error body through it.",
    },
    Rule {
        name: "browser-launch",
        job: "launch the portal test browser",
        patterns: &["chromium.launch("],
        covers: |path| {
            [".js", ".mjs", ".cjs", ".ts"]
                .iter()
                .any(|extension| path.ends_with(extension))
        },
        tracked: Some(325),
        why: "Each launch picks its own browser options, so a portal test passes or fails \
              depending on which launch it uses.",
        home: "Launch the browser from one shared portal test function.",
    },
];

fn rust_source(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "rs")
}

/// Whether `path` is test code, whose expected values repeat what the code
/// under test does on purpose.
fn test_code(path: &str) -> bool {
    path.starts_with("tests/") || path.contains("/tests/") || path.ends_with("/tests.rs")
}

/// One line that does a rule's job.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) path: String,
    /// The line, counted from 1.
    pub(crate) line: usize,
}

/// A rule whose job the code does in more than one file.
#[derive(Debug)]
pub(crate) struct Finding<'a> {
    pub(crate) rule: &'a Rule,
    pub(crate) places: Vec<Place>,
}

impl Finding<'_> {
    fn files(&self) -> usize {
        let mut files: Vec<&str> = self
            .places
            .iter()
            .map(|place| place.path.as_str())
            .collect();
        files.dedup();
        files.len()
    }
}

/// What the scan does with a finding.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// The rule names the issue that tracks it.
    Tracked(u32),
    /// An issue labeled `audit` holds the rule's marker.
    Filed(u64),
    /// No issue covers it.
    New,
}

/// Runs the scan, and with `--file-issues`, opens an issue for each new
/// finding.
///
/// # Errors
///
/// Returns an error when an argument is unknown, Git can't list the files, or
/// the GitHub CLI fails.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let file_issues = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(flag), None) if flag == "--file-issues" => true,
        _ => return Err(USAGE.into()),
    };
    let root = workspace_root();
    let repository =
        std::env::var("GITHUB_REPOSITORY").unwrap_or_else(|_| DEFAULT_REPOSITORY.to_owned());
    let commit = succeeded(
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["rev-parse", "HEAD"])
            .output()?,
        "git rev-parse HEAD",
    )?;
    let commit = commit.trim();
    let paths = succeeded(
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["ls-files", "-z"])
            .output()?,
        "git ls-files",
    )?;
    let findings = scan(
        &RULES,
        paths.split('\0').filter(|path| !path.is_empty()),
        |path| fs::read_to_string(root.join(path)).ok(),
    );
    let issues = if file_issues {
        audit_issues(&gh(
            &repository,
            &[
                "issue",
                "list",
                "--label",
                LABELS[0],
                "--state",
                "all",
                "--limit",
                "1000",
                "--json",
                "number,body",
            ],
        )?)?
    } else {
        Vec::new()
    };
    let mut out = io::stdout().lock();
    for finding in &findings {
        let status = status(finding, &issues);
        let summary = format!(
            "{}: {} places in {} files",
            finding.rule.name,
            finding.places.len(),
            finding.files()
        );
        match status {
            Status::Tracked(number) => writeln!(out, "{summary}, tracked by #{number}")?,
            Status::Filed(number) => writeln!(out, "{summary}, already filed as #{number}")?,
            Status::New if file_issues => {
                let url = gh(
                    &repository,
                    &[
                        "issue",
                        "create",
                        "--title",
                        &title(finding.rule),
                        "--body",
                        &body(finding, &repository, commit),
                        "--label",
                        LABELS[0],
                        "--label",
                        LABELS[1],
                    ],
                )?;
                writeln!(out, "{summary}, filed as {}", url.trim())?;
            }
            Status::New => writeln!(out, "{summary}, new; --file-issues files it")?,
        }
    }
    if findings.is_empty() {
        writeln!(out, "Each job the scan checks has one way in the code.")?;
    }
    Ok(())
}

/// Finds, for each rule, the lines in the files it covers that hold one of its
/// patterns, and keeps a rule whose places span more than one file. A line
/// that starts a comment is not a place.
pub(crate) fn scan<'a, 'p>(
    rules: &'a [Rule],
    paths: impl IntoIterator<Item = &'p str>,
    read: impl Fn(&str) -> Option<String>,
) -> Vec<Finding<'a>> {
    let mut paths: Vec<&str> = paths.into_iter().collect();
    paths.sort_unstable();
    rules
        .iter()
        .filter_map(|rule| {
            let mut places = Vec::new();
            for path in paths.iter().filter(|path| (rule.covers)(path)) {
                let Some(text) = read(path) else { continue };
                for (index, line) in text.lines().enumerate() {
                    let code = line.trim_start();
                    if code.starts_with("//") || code.starts_with("/*") || code.starts_with('*') {
                        continue;
                    }
                    if rule.patterns.iter().any(|pattern| code.contains(pattern)) {
                        places.push(Place {
                            path: (*path).to_owned(),
                            line: index + 1,
                        });
                    }
                }
            }
            let finding = Finding { rule, places };
            (finding.files() > 1).then_some(finding)
        })
        .collect()
}

/// Reads the number and body of each issue in the GitHub CLI's JSON list.
pub(crate) fn audit_issues(json: &str) -> Result<Vec<(u64, String)>, Box<dyn Error>> {
    let list: Value = serde_json::from_str(json)?;
    list.as_array()
        .ok_or("gh issue list did not return a list")?
        .iter()
        .map(|issue| {
            let number = issue["number"]
                .as_u64()
                .ok_or("an issue in the list has no number")?;
            let body = issue["body"].as_str().unwrap_or_default().to_owned();
            Ok((number, body))
        })
        .collect()
}

fn marker(rule: &Rule) -> String {
    format!("<!-- consistency-scan: {} -->", rule.name)
}

/// Whether an issue already covers a finding.
pub(crate) fn status(finding: &Finding<'_>, issues: &[(u64, String)]) -> Status {
    if let Some(number) = finding.rule.tracked {
        return Status::Tracked(number);
    }
    let marker = marker(finding.rule);
    issues
        .iter()
        .find(|(_, body)| body.contains(&marker))
        .map_or(Status::New, |(number, _)| Status::Filed(*number))
}

fn title(rule: &Rule) -> String {
    format!("Choose one way to {}", rule.job)
}

/// Writes the decision issue for a finding, with links pinned to `commit`.
pub(crate) fn body(finding: &Finding<'_>, repository: &str, commit: &str) -> String {
    let rule = finding.rule;
    let blob = format!("https://github.com/{repository}/blob/{commit}");
    let mut places = String::new();
    for place in &finding.places {
        // Writing to a String can't fail.
        let _ = writeln!(
            places,
            "| [{path}:{line}]({blob}/{path}#L{line}) |",
            path = place.path,
            line = place.line
        );
    }
    format!(
        "The weekly consistency scan found {count} places in {files} files that {job} each in \
         their own way, with no shared home in the [building blocks catalog]({blob}/docs/architecture.md#building-blocks).\n\
         \n\
         ## Decision needed\n\
         \n\
         Choose whether the code keeps one way to {job}. The scan recommends option A.\n\
         \n\
         ## What we do today\n\
         \n\
         | Place |\n\
         | --- |\n\
         {places}\
         \n\
         ## Why it matters\n\
         \n\
         {why}\n\
         \n\
         ## Options\n\
         \n\
         | Option | What changes | Pros | Cons |\n\
         | --- | --- | --- | --- |\n\
         | A. One home | {home} The catalog gains a row, and a behavior test or a lint keeps a second way out. | A fix reaches every place, and a new fake gets the same behavior. | The change touches each place, and a place that needs a different behavior says so in the home. |\n\
         | B. Keep each way | The catalog records each way and why it differs. | No code changes. | The ways keep drifting, and review has to catch each new copy. |\n\
         | C. Leave it | Nothing changes. | No work. | The ways drift unnoticed. |\n\
         \n\
         ## Recommendation\n\
         \n\
         Option A, because the places differ in behavior where a client can see it, and the [DRY principle]({blob}/docs/design/principles.md#p14-dont-repeat-yourself-dry) gives each piece of knowledge one home.\n\
         \n\
         ## How to decide\n\
         \n\
         Comment with the option you choose. The pull request that carries it out adds the catalog row and its guard, as [Do each job one way]({blob}/CONTRIBUTING.md#do-each-job-one-way) describes. Closing this issue as not planned keeps the code as it is, and the scan doesn't raise it again.\n\
         \n\
         {marker}\n",
        count = finding.places.len(),
        files = finding.files(),
        job = rule.job,
        why = rule.why,
        home = rule.home,
        marker = marker(rule),
    )
}

fn gh(repository: &str, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new("gh")
        .args(args)
        .args(["--repo", repository])
        .output()
        .map_err(|error| format!("could not run gh: {error}"))?;
    succeeded(output, &format!("gh {} {}", args[0], args[1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const RULE: Rule = Rule {
        name: "sample",
        job: "do the sample job",
        patterns: &["fn sample("],
        covers: |path| rust_source(path) && !test_code(path),
        tracked: None,
        why: "The copies differ.",
        home: "Keep one.",
    };

    fn files(entries: &[(&str, &str)]) -> HashMap<String, String> {
        entries
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect()
    }

    fn run_scan<'a>(rules: &'a [Rule], tree: &HashMap<String, String>) -> Vec<Finding<'a>> {
        scan(rules, tree.keys().map(String::as_str), |path| {
            tree.get(path).cloned()
        })
    }

    #[test]
    fn a_job_done_in_two_files_is_a_finding_with_each_place() {
        let tree = files(&[
            ("crates/b/src/lib.rs", "use x;\nfn sample() {}\n"),
            ("crates/a/src/lib.rs", "pub fn sample() {}\n"),
        ]);
        let findings = run_scan(&[RULE], &tree);
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].places,
            [
                Place {
                    path: "crates/a/src/lib.rs".into(),
                    line: 1
                },
                Place {
                    path: "crates/b/src/lib.rs".into(),
                    line: 2
                },
            ]
        );
    }

    #[test]
    fn one_file_test_code_comments_and_documentation_are_not_findings() {
        let tree = files(&[
            ("crates/a/src/lib.rs", "fn sample() {}\nfn sample() {}\n"),
            ("crates/a/tests/start.rs", "fn sample() {}\n"),
            (
                "crates/b/src/lib.rs",
                "/// Calls fn sample() once.\n// fn sample()\n",
            ),
            ("docs/architecture.md", "fn sample()\n"),
        ]);
        assert!(run_scan(&[RULE], &tree).is_empty());
    }

    #[test]
    fn a_closed_or_open_issue_with_the_marker_stops_a_second_issue() {
        let tree = files(&[
            ("crates/a/src/lib.rs", "fn sample() {}\n"),
            ("crates/b/src/lib.rs", "fn sample() {}\n"),
        ]);
        let findings = run_scan(&[RULE], &tree);
        let issues = audit_issues(
            r#"[{"number":7,"body":"other"},{"number":9,"body":"text\n<!-- consistency-scan: sample -->\n"}]"#,
        )
        .unwrap();
        assert_eq!(status(&findings[0], &issues), Status::Filed(9));
        assert_eq!(status(&findings[0], &issues[..1]), Status::New);
        let tracked = Rule {
            tracked: Some(325),
            ..RULE
        };
        let findings = run_scan(std::slice::from_ref(&tracked), &tree);
        assert_eq!(status(&findings[0], &[]), Status::Tracked(325));
    }

    #[test]
    fn a_filed_issue_is_found_again_on_the_next_run() {
        let tree = files(&[
            ("crates/a/src/lib.rs", "fn sample() {}\n"),
            ("crates/b/src/lib.rs", "fn sample() {}\n"),
        ]);
        let findings = run_scan(&[RULE], &tree);
        let filed = body(&findings[0], "Azure/double", "abc");
        assert_eq!(status(&findings[0], &[(12, filed)]), Status::Filed(12));
    }

    #[test]
    fn every_rule_finds_its_job_in_two_source_files() {
        for rule in &RULES {
            let pattern = rule.patterns[0];
            let (a, b) = if rule.name == "browser-launch" {
                ("portal/a.mjs", "portal/b.mjs")
            } else {
                ("crates/a/src/lib.rs", "crates/b/src/lib.rs")
            };
            let tree = files(&[(a, pattern), (b, pattern)]);
            let findings = scan(
                std::slice::from_ref(rule),
                tree.keys().map(String::as_str),
                |path| tree.get(path).cloned(),
            );
            assert_eq!(findings.len(), 1, "{}", rule.name);
        }
    }

    #[test]
    fn an_unknown_argument_prints_the_usage() {
        let error = run([OsString::from("--other")]).unwrap_err();
        assert_eq!(error.to_string(), USAGE);
    }
}
