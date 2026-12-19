//! Finds code that does one job in several ways, for the weekly consistency
//! scan, and with `--file-issues` opens one decision issue for each new
//! finding.
//!
//! The scan is deterministic: each rule in [`RULES`] names a job from the
//! building blocks catalog in `docs/architecture.md` and how to find the code
//! that does it. A rule covers only code, build, or test infrastructure where
//! the ways behave differently or invite a bug, and where choosing one way
//! needs a maintainer. Documentation that repeats a fact, and wording or
//! style, are never a rule: the change that edits the fact updates its
//! documentation in review. No rule proposes a check that compares file text;
//! a guard is a behavior test or a code-analysis lint.
//!
//! The scan reads the files of the commit at `HEAD`, not the working tree, so
//! each link in an issue points at the line the scan read.
//!
//! An issue carries a hidden marker with its rule's name. The scan never opens
//! a second issue for a marker that any issue labeled `audit` holds, open or
//! closed, so a maintainer who closes an issue has decided it, and the scan
//! doesn't raise it again.

use std::collections::HashMap;
use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::str::FromStr as _;

use proc_macro2::{TokenStream, TokenTree};
use serde_json::Value;

use crate::{succeeded, workspace_root};

const USAGE: &str = "Usage: cargo xtask consistency-scan [--file-issues]";

/// The repository that links and issues name when `GITHUB_REPOSITORY` is
/// unset.
const DEFAULT_REPOSITORY: &str = "Azure/double";

const LABELS: [&str; 2] = ["audit", "needs human decision"];

/// The number of issues the scan asks GitHub for on each page of the list.
const PAGE: usize = 100;

/// How a rule finds the places that do its job.
#[derive(Debug)]
pub(crate) enum Finds {
    /// A line outside a comment that holds one of these texts.
    Text(&'static [&'static str]),
    /// A Rust function definition with this name, found in the tokens, so a
    /// comment or a string that holds the name isn't a place.
    RustFunction(&'static str),
}

/// One job that the code does in several ways, and how to find each way.
#[derive(Debug)]
pub(crate) struct Rule {
    /// The name in the issue's marker, which never changes once an issue
    /// holds it.
    pub(crate) name: &'static str,
    /// The job, as a phrase that follows "Choose one way to".
    pub(crate) job: &'static str,
    /// How to find a place doing the job.
    pub(crate) finds: Finds,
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
        finds: Finds::RustFunction("json_response"),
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
        finds: Finds::Text(&["\"error\":{", "\"error\": {"]),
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
        finds: Finds::Text(&["chromium.launch("]),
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

/// Runs the GitHub CLI with some arguments and returns its standard output.
type Gh<'a> = dyn FnMut(&[&str]) -> Result<String, Box<dyn Error>> + 'a;

/// Runs the scan, and with `--file-issues`, opens an issue for each new
/// finding.
///
/// # Errors
///
/// Returns an error when an argument is unknown, Git can't read the commit,
/// or the GitHub CLI fails.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let file_issues = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(flag), None) if flag == "--file-issues" => true,
        _ => return Err(USAGE.into()),
    };
    let repository =
        std::env::var("GITHUB_REPOSITORY").unwrap_or_else(|_| DEFAULT_REPOSITORY.to_owned());
    let mut gh = |args: &[&str]| {
        let output = Command::new("gh")
            .args(args)
            .output()
            .map_err(|error| format!("could not run gh: {error}"))?;
        succeeded(output, &format!("gh {} {}", args[0], args[1]))
    };
    execute(
        &RULES,
        workspace_root(),
        &repository,
        file_issues.then_some(&mut gh as &mut Gh<'_>),
        &mut io::stdout().lock(),
    )
}

/// Scans the commit at `HEAD` in `root` and reports each finding to `out`.
/// With `gh`, looks up the audit issues and opens an issue for each new
/// finding; without it, checks no issues and opens none.
fn execute(
    rules: &[Rule],
    root: &Path,
    repository: &str,
    mut gh: Option<&mut Gh<'_>>,
    out: &mut dyn Write,
) -> Result<(), Box<dyn Error>> {
    let commit = git(root, &["rev-parse", "HEAD"])?;
    let commit = commit.trim();
    let paths = git(root, &["ls-tree", "-r", "-z", "--name-only", commit])?;
    let paths: Vec<&str> = paths
        .split('\0')
        .filter(|path| !path.is_empty() && rules.iter().any(|rule| (rule.covers)(path)))
        .collect();
    let contents = read_commit(root, commit, &paths)?;
    let findings = scan(rules, paths.iter().copied(), |path| {
        contents.get(path).cloned()
    });
    let issues = match gh.as_mut() {
        Some(gh) => audit_issues(repository, &mut **gh)?,
        None => Vec::new(),
    };
    for finding in &findings {
        let summary = format!(
            "{}: {} places in {} files",
            finding.rule.name,
            finding.places.len(),
            finding.files()
        );
        match (status(finding, &issues), gh.as_mut()) {
            (Status::Tracked(number), _) => writeln!(out, "{summary}, tracked by #{number}")?,
            (Status::Filed(number), _) => {
                writeln!(out, "{summary}, already filed as #{number}")?;
            }
            (Status::New, Some(gh)) => {
                let url = gh(&[
                    "issue",
                    "create",
                    "--repo",
                    repository,
                    "--title",
                    &title(finding.rule),
                    "--body",
                    &body(finding, repository, commit),
                    "--label",
                    LABELS[0],
                    "--label",
                    LABELS[1],
                ])?;
                writeln!(out, "{summary}, filed as {}", url.trim())?;
            }
            (Status::New, None) => writeln!(
                out,
                "{summary}, not checked against audit issues; --file-issues checks and files it"
            )?,
        }
    }
    if findings.is_empty() {
        writeln!(out, "Each job the scan checks has one way in the code.")?;
    }
    Ok(())
}

fn git(root: &Path, args: &[&str]) -> Result<String, Box<dyn Error>> {
    succeeded(
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()?,
        &format!("git {}", args[0]),
    )
}

/// Reads each path's contents at `commit` through one `git cat-file --batch`.
/// A file that isn't UTF-8 has no contents.
fn read_commit(
    root: &Path,
    commit: &str,
    paths: &[&str],
) -> Result<HashMap<String, String>, Box<dyn Error>> {
    let mut input = String::new();
    for path in paths {
        let _ = writeln!(input, "{commit}:{path}");
    }
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or("git cat-file has no input")?;
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output()?;
    writer
        .join()
        .map_err(|_panic| "writing to git cat-file panicked")??;
    let output = output
        .status
        .success()
        .then_some(output.stdout)
        .ok_or_else(|| format!("git cat-file failed with {}", output.status))?;
    let mut contents = HashMap::new();
    let mut rest = output.as_slice();
    for path in paths {
        let end = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or("git cat-file ended early")?;
        let header = std::str::from_utf8(&rest[..end])?;
        rest = &rest[end + 1..];
        if header.ends_with(" missing") {
            continue;
        }
        let size: usize = header.rsplit(' ').next().unwrap_or_default().parse()?;
        let blob = rest.get(..size).ok_or("git cat-file ended early")?;
        if let Ok(text) = std::str::from_utf8(blob) {
            contents.insert((*path).to_owned(), text.to_owned());
        }
        rest = rest.get(size + 1..).unwrap_or_default();
    }
    Ok(contents)
}

/// Finds, for each rule, the places in the files it covers that do its job,
/// and keeps a rule whose places span more than one file.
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
                let lines = match rule.finds {
                    Finds::Text(patterns) => text_lines(&text, patterns),
                    Finds::RustFunction(name) => function_lines(&text, name),
                };
                places.extend(lines.into_iter().map(|line| Place {
                    path: (*path).to_owned(),
                    line,
                }));
            }
            let finding = Finding { rule, places };
            (finding.files() > 1).then_some(finding)
        })
        .collect()
}

/// The lines, counted from 1, that hold one of `patterns` and don't start a
/// comment.
fn text_lines(text: &str, patterns: &[&str]) -> Vec<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.trim_start();
            !(code.starts_with("//") || code.starts_with("/*") || code.starts_with('*'))
                && patterns.iter().any(|pattern| code.contains(pattern))
        })
        .map(|(index, _)| index + 1)
        .collect()
}

/// The lines, counted from 1, where Rust source defines a function named
/// `name`. Source that doesn't tokenize has none.
fn function_lines(source: &str, name: &str) -> Vec<usize> {
    fn walk(tokens: TokenStream, name: &str, lines: &mut Vec<usize>) {
        let mut after_fn = false;
        for token in tokens {
            if let TokenTree::Group(group) = &token {
                walk(group.stream(), name, lines);
            }
            if let TokenTree::Ident(ident) = &token
                && after_fn
                && *ident == name
            {
                lines.push(ident.span().start().line);
            }
            after_fn = matches!(&token, TokenTree::Ident(word) if *word == "fn");
        }
    }
    let mut lines = Vec::new();
    if let Ok(tokens) = TokenStream::from_str(source) {
        walk(tokens, name, &mut lines);
    }
    lines
}

/// Lists every issue labeled `audit`, in any state, page by page until a page
/// comes back short, and returns each one's number and body.
fn audit_issues(repository: &str, gh: &mut Gh<'_>) -> Result<Vec<(u64, String)>, Box<dyn Error>> {
    let mut issues = Vec::new();
    for page in 1.. {
        let list = gh(&[
            "api",
            &format!(
                "repos/{repository}/issues?labels={}&state=all&per_page={PAGE}&page={page}",
                LABELS[0]
            ),
        ])?;
        let page = parse_issues(&list)?;
        let short = page.len() < PAGE;
        issues.extend(page);
        if short {
            break;
        }
    }
    Ok(issues)
}

/// Reads the number and body of each issue in a JSON list from GitHub.
fn parse_issues(json: &str) -> Result<Vec<(u64, String)>, Box<dyn Error>> {
    let list: Value = serde_json::from_str(json)?;
    list.as_array()
        .ok_or("GitHub did not return a list of issues")?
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    use serde_json::json;

    const RULE: Rule = Rule {
        name: "sample",
        job: "do the sample job",
        finds: Finds::Text(&["fn sample("]),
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

    /// Makes a Git repository that commits `entries`, in a directory of its
    /// own for the test `name`.
    fn repository(name: &str, entries: &[(&str, &str)]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("consistency-scan-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        write(&root, entries);
        git(&root, &["init", "-q"]).unwrap();
        git(&root, &["add", "."]).unwrap();
        git(
            &root,
            &[
                "-c",
                "user.name=Scan",
                "-c",
                "user.email=scan@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                "start",
            ],
        )
        .unwrap();
        root
    }

    fn write(root: &Path, entries: &[(&str, &str)]) {
        for (path, text) in entries {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    /// A stand-in for the GitHub CLI that keeps the issues it creates and
    /// lists them, closed, on the pages that follow `before`.
    struct StandIn {
        before: Vec<Value>,
        created: Vec<(Vec<String>, String)>,
    }

    impl StandIn {
        fn new(before: Vec<Value>) -> Self {
            Self {
                before,
                created: Vec::new(),
            }
        }

        fn gh(&mut self, args: &[&str]) -> Result<String, Box<dyn Error>> {
            match args {
                ["api", path] => {
                    let page: usize = path.rsplit("page=").next().unwrap().parse()?;
                    let mut all = self.before.clone();
                    for (index, (_, body)) in self.created.iter().enumerate() {
                        all.push(json!({
                            "number": 1000 + index,
                            "state": "closed",
                            "body": body,
                        }));
                    }
                    let page: Vec<Value> =
                        all.into_iter().skip((page - 1) * PAGE).take(PAGE).collect();
                    Ok(Value::Array(page).to_string())
                }
                ["issue", "create", rest @ ..] => {
                    let body = rest.iter().position(|arg| *arg == "--body").unwrap();
                    self.created.push((
                        args.iter().map(|arg| (*arg).to_owned()).collect(),
                        rest[body + 1].to_owned(),
                    ));
                    Ok(format!(
                        "https://github.com/Azure/double/issues/{}\n",
                        999 + self.created.len()
                    ))
                }
                _ => Err(format!("unexpected gh {args:?}").into()),
            }
        }
    }

    fn execute_with(rules: &[Rule], root: &Path, stand_in: Option<&mut StandIn>) -> String {
        let mut out = Vec::new();
        match stand_in {
            Some(stand_in) => {
                let mut gh = |args: &[&str]| stand_in.gh(args);
                execute(rules, root, "Azure/double", Some(&mut gh), &mut out).unwrap();
            }
            None => execute(rules, root, "Azure/double", None, &mut out).unwrap(),
        }
        String::from_utf8(out).unwrap()
    }

    const TWO_PLACES: [(&str, &str); 2] = [
        ("crates/a/src/lib.rs", "fn sample() {}\n"),
        ("crates/b/src/lib.rs", "fn sample() {}\n"),
    ];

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
    fn the_json_response_rule_finds_definitions_and_not_its_own_rule() {
        let rules = std::slice::from_ref(&RULES[0]);
        let mut tree = files(&[
            ("crates/a/src/lib.rs", "pub(crate) fn json_response() {}\n"),
            (
                "xtask/src/consistency_scan.rs",
                include_str!("consistency_scan.rs"),
            ),
        ]);
        assert!(run_scan(rules, &tree).is_empty());
        tree.insert(
            "crates/b/src/lib.rs".into(),
            "mod x {\n    fn json_response() {}\n}\n".into(),
        );
        assert_eq!(
            run_scan(rules, &tree)[0].places,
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
    fn a_tracked_rule_names_its_issue() {
        let tracked = Rule {
            tracked: Some(325),
            ..RULE
        };
        let findings = run_scan(std::slice::from_ref(&tracked), &files(&TWO_PLACES));
        assert_eq!(status(&findings[0], &[]), Status::Tracked(325));
    }

    #[test]
    fn every_rule_finds_its_job_in_two_source_files() {
        for rule in &RULES {
            let place = match rule.finds {
                Finds::Text(patterns) => patterns[0].to_owned(),
                Finds::RustFunction(name) => format!("fn {name}() {{}}"),
            };
            let (a, b) = if rule.name == "browser-launch" {
                ("portal/a.mjs", "portal/b.mjs")
            } else {
                ("crates/a/src/lib.rs", "crates/b/src/lib.rs")
            };
            let tree = files(&[(a, &place), (b, &place)]);
            assert_eq!(
                run_scan(std::slice::from_ref(rule), &tree).len(),
                1,
                "{}",
                rule.name
            );
        }
    }

    #[test]
    fn the_scan_files_one_issue_and_none_on_the_next_run_after_it_is_closed() {
        let root = repository("rerun", &TWO_PLACES);
        let unchecked = execute_with(&[RULE], &root, None);
        assert!(
            unchecked.contains("not checked against audit issues"),
            "{unchecked}"
        );

        let mut stand_in = StandIn::new(Vec::new());
        let first = execute_with(&[RULE], &root, Some(&mut stand_in));
        let second = execute_with(&[RULE], &root, Some(&mut stand_in));
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(stand_in.created.len(), 1);
        let (args, body) = &stand_in.created[0];
        for expected in ["--repo", "Azure/double", "audit", "needs human decision"] {
            assert!(
                args.iter().any(|arg| arg == expected),
                "{expected}: {args:?}"
            );
        }
        assert!(body.contains("<!-- consistency-scan: sample -->"));
        assert!(
            first.contains("filed as https://github.com/Azure/double/issues/1000"),
            "{first}"
        );
        assert!(second.contains("already filed as #1000"), "{second}");
    }

    #[test]
    fn an_issue_beyond_the_first_page_stops_a_second_issue() {
        let root = repository("pages", &TWO_PLACES);
        let mut before: Vec<Value> = (1..=PAGE)
            .map(|number| json!({"number": number, "body": "other"}))
            .collect();
        before.push(json!({
            "number": 1 + PAGE,
            "state": "closed",
            "body": "<!-- consistency-scan: sample -->",
        }));
        let mut stand_in = StandIn::new(before);
        let out = execute_with(&[RULE], &root, Some(&mut stand_in));
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(stand_in.created, Vec::<(Vec<String>, String)>::new());
        assert!(
            out.contains(&format!("already filed as #{}", 1 + PAGE)),
            "{out}"
        );
    }

    #[test]
    fn the_issue_links_to_the_lines_of_the_commit_not_the_working_tree() {
        let root = repository("worktree", &TWO_PLACES);
        let commit = git(&root, &["rev-parse", "HEAD"]).unwrap();
        write(
            &root,
            &[
                ("crates/a/src/lib.rs", "\n\nfn sample() {}\n"),
                ("crates/c/src/lib.rs", "fn sample() {}\n"),
            ],
        );
        let mut stand_in = StandIn::new(Vec::new());
        execute_with(&[RULE], &root, Some(&mut stand_in));
        fs::remove_dir_all(&root).unwrap();

        let body = &stand_in.created[0].1;
        let blob = format!("https://github.com/Azure/double/blob/{}", commit.trim());
        assert!(
            body.contains(&format!("({blob}/crates/a/src/lib.rs#L1)")),
            "{body}"
        );
        assert!(!body.contains("#L3"), "{body}");
        assert!(!body.contains("crates/c"), "{body}");
        assert!(body.contains("2 places in 2 files"), "{body}");
    }

    #[test]
    fn an_unknown_argument_prints_the_usage() {
        let error = run([OsString::from("--other")]).unwrap_err();
        assert_eq!(error.to_string(), USAGE);
    }
}
