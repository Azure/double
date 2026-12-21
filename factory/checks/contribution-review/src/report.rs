//! Groups the changed paths for review and writes the Markdown report.

use crate::{
    classify::{self, Kind},
    git::Change,
};
use std::collections::BTreeSet;

/// One revision as the user named it and as Git resolved it.
pub struct Revision {
    /// The name given on the command line.
    pub name: String,
    /// The full commit identifier.
    pub commit: String,
}

/// A rule file that changed.
struct Rule {
    path: String,
    status: &'static str,
    kind: &'static str,
}

/// The code a change touches in one package, with the tests and documentation that count for it.
struct Package {
    directory: String,
    code: Vec<String>,
    tests: Vec<String>,
    docs: Vec<String>,
}

impl Package {
    /// The updates this package's code change lacks.
    fn missing(&self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.tests.is_empty() {
            missing.push("a test update");
        }
        if self.docs.is_empty() {
            missing.push("a documentation update");
        }
        missing
    }
}

/// The review of one change.
pub struct Review {
    rules: Vec<Rule>,
    packages: Vec<Package>,
    other: Vec<(String, &'static str)>,
    empty: bool,
}

impl Review {
    /// Sorts the changes. `packages` holds every package directory in either revision.
    ///
    /// Code belongs to its innermost package. A test or documentation file counts for that
    /// package when it sits in the package or in a package that contains it, so a change to the
    /// repository's own README counts for every package. A test in the repository root package
    /// counts only for root code, because root test data, such as another check's fixtures,
    /// doesn't test a package inside the root. Deleted tests and documentation are listed as
    /// other changes. Rule files are listed for maintainer review and never count as tests or
    /// documentation.
    pub fn new(changes: &[Change], packages: &BTreeSet<String>) -> Self {
        let mut rules = Vec::new();
        let mut code: Vec<Package> = Vec::new();
        let mut support = Vec::new();
        for change in changes {
            let class = classify::classify(&change.path);
            if let Some(kind) = class.rule {
                rules.push(Rule {
                    path: change.path.clone(),
                    status: change.status,
                    kind,
                });
            }
            let package = classify::package_of(packages, &change.path);
            match class.kind {
                Kind::Code => match code.iter_mut().find(|p| p.directory == package) {
                    Some(found) => found.code.push(change.path.clone()),
                    None => code.push(Package {
                        directory: package.to_owned(),
                        code: vec![change.path.clone()],
                        tests: Vec::new(),
                        docs: Vec::new(),
                    }),
                },
                Kind::Test | Kind::Docs if !matches!(change.status, "deleted" | "conflicted") => {
                    support.push((change, class.kind, package));
                }
                Kind::Test | Kind::Docs | Kind::Other => {}
            }
        }
        code.sort_by(|a, b| a.directory.cmp(&b.directory));
        let mut counted = BTreeSet::new();
        for package in &mut code {
            for (change, kind, home) in &support {
                let counts = *home == package.directory
                    || (classify::contains(home, &package.directory)
                        && !(home.is_empty() && *kind == Kind::Test));
                if counts {
                    let list = if *kind == Kind::Test {
                        &mut package.tests
                    } else {
                        &mut package.docs
                    };
                    list.push(change.path.clone());
                    counted.insert(change.path.as_str());
                }
            }
        }
        let other = changes
            .iter()
            .filter(|change| {
                let class = classify::classify(&change.path);
                class.rule.is_none()
                    && class.kind != Kind::Code
                    && !counted.contains(change.path.as_str())
            })
            .map(|change| (change.path.clone(), change.status))
            .collect();
        Self {
            rules,
            packages: code,
            other,
            empty: changes.is_empty(),
        }
    }

    /// Lists every rule file in `branch`, the branch's whole change from its merge base, instead
    /// of only those in the fix. A re-review keeps asking a maintainer to approve every rule
    /// change in the pull request, whatever the fix touched.
    pub fn with_rules_of(mut self, branch: &[Change]) -> Self {
        self.rules = branch
            .iter()
            .filter_map(|change| {
                classify::classify(&change.path).rule.map(|kind| Rule {
                    path: change.path.clone(),
                    status: change.status,
                    kind,
                })
            })
            .collect();
        self
    }

    /// Whether every package with a code change also has a test update and a documentation
    /// update.
    pub fn complete(&self) -> bool {
        self.packages
            .iter()
            .all(|package| package.missing().is_empty())
    }

    /// Writes the report. Rule changes come first because a maintainer must approve them
    /// whatever else the change does.
    ///
    /// A re-review names the earlier reviewed head in `since`, and the report then lists only
    /// what the fix changed.
    pub fn render(
        &self,
        base: &Revision,
        head: &Revision,
        from: &str,
        since: Option<&Revision>,
    ) -> String {
        let mut lines = vec![
            "# Contribution review".to_owned(),
            String::new(),
            format!(
                "Head `{}` ({}) compared with base `{}` ({}), from their merge base {}.",
                head.name,
                short(&head.commit),
                base.name,
                short(&base.commit),
                short(from)
            ),
        ];
        if let Some(since) = since {
            lines.extend([
                String::new(),
                format!(
                    "Re-review since `{}` ({}). The code, test, and documentation sections list only \
                     the files the fix changed since that head, without changes that came from \
                     base. Maintainer review required lists every rule file the branch changes.",
                    since.name,
                    short(&since.commit)
                ),
            ]);
        }
        if self.empty {
            let text = if since.is_some() {
                "The fix changed no files."
            } else {
                "No files changed."
            };
            lines.extend([String::new(), text.to_owned()]);
        }
        if !self.rules.is_empty() {
            lines.extend([
                String::new(),
                "## Maintainer review required".to_owned(),
                String::new(),
                "These files set rules that agents or contributors follow. A maintainer approves \
                 each change before it merges."
                    .to_owned(),
                String::new(),
            ]);
            lines.extend(
                self.rules
                    .iter()
                    .map(|rule| format!("- `{}` ({}): {}", rule.path, rule.status, rule.kind)),
            );
        }
        if !self.packages.is_empty() {
            lines.extend([String::new(), "## Code changes".to_owned()]);
            for package in &self.packages {
                lines.extend(section(package));
            }
        }
        if !self.other.is_empty() {
            lines.extend([String::new(), "## Other changes".to_owned(), String::new()]);
            lines.extend(
                self.other
                    .iter()
                    .map(|(path, status)| format!("- `{path}` ({status})")),
            );
        }
        lines.push(String::new());
        lines.join("\n")
    }
}

/// The report section for one package.
fn section(package: &Package) -> Vec<String> {
    let heading = if package.directory.is_empty() {
        "### Repository root".to_owned()
    } else {
        format!("### `{}`", package.directory)
    };
    let missing = package.missing();
    let result = if missing.is_empty() {
        "test and documentation updates present. The reviewer checks that they cover the \
         changed behavior."
            .to_owned()
    } else {
        format!("incomplete, missing {}.", missing.join(" and "))
    };
    vec![
        String::new(),
        heading,
        String::new(),
        format!("- Code: {}", list(&package.code)),
        format!("- Tests: {}", list(&package.tests)),
        format!("- Documentation: {}", list(&package.docs)),
        format!("- Result: {result}"),
    ]
}

/// The paths in backticks, separated by commas, or `none`.
fn list(paths: &[String]) -> String {
    if paths.is_empty() {
        "none".to_owned()
    } else {
        paths
            .iter()
            .map(|path| format!("`{path}`"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The first seven characters of a commit identifier.
fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}
