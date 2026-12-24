//! Writes each service page that a YAML file describes, for `cargo xtask pages`.
//!
//! A YAML file in a service's folder under `docs/services`, such as
//! `docs/services/azure-devops/operations.yaml`, holds a whole page: its title, its prose, its
//! status labels, and its tables, with every detail of each row. The task writes the Markdown page
//! beside it, `operations.md`, where each table shows one line per row with a link to the row's
//! entry in the YAML file. `cargo xtask pages --check` fails on each page that differs from what
//! its YAML file renders, and `cargo xtask lint-content` runs the same check.

mod page;
mod yaml;

use std::error::Error;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use self::page::Page;

/// The folder that holds a folder for each service's pages.
const PAGES: &str = "docs/services";
/// The comments around the table that `cargo xtask coverage` writes, which a page keeps as it is.
const COVERAGE_START: &str = "<!-- operations:start -->";
const COVERAGE_END: &str = "<!-- operations:end -->";

/// Writes each service page under `root` whose text differs from what its YAML file renders, and
/// prints one line for each page, `Wrote <page>.` or `<page> is current.`
///
/// # Errors
///
/// Returns an error that lists every YAML file the task can't render, before it writes any page,
/// or says what it couldn't read or write.
pub(crate) fn write(root: &Path, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let mut problems = Vec::new();
    let mut pages = Vec::new();
    for source in sources(root)? {
        let target = page_of(&source);
        let current = current(root, &target)?;
        match rendered(&source, &read(root, &source)?, current.as_deref()) {
            Err(problem) => problems.push(invalid(&source, &problem).to_string()),
            Ok(text) => pages.push((target, current.as_deref() == Some(text.as_str()), text)),
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n").into());
    }
    for (target, is_current, text) in &pages {
        if *is_current {
            writeln!(out, "{target} is current.")?;
        } else {
            fs::write(root.join(target), text)
                .map_err(|error| format!("Couldn't write {target}: {error}."))?;
            writeln!(out, "Wrote {target}.")?;
        }
    }
    Ok(())
}

/// A line for each service page under `root` that differs from what its YAML file renders, and for
/// each YAML file that doesn't render, with what to do about it.
///
/// # Errors
///
/// Returns an error that says which file the task couldn't read.
pub(crate) fn stale(root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut stale = Vec::new();
    for source in sources(root)? {
        let current = current(root, &page_of(&source))?;
        if let Some(finding) = check(&source, &read(root, &source)?, current.as_deref()) {
            stale.push(finding.to_string());
        }
    }
    Ok(stale)
}

/// A YAML file that doesn't render, or a page that differs from what its YAML file renders.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    /// The file to change.
    pub(crate) path: String,
    /// The line of the YAML file that has the problem, or `None` for a stale page.
    pub(crate) line: Option<usize>,
    /// What's wrong and what to do about it.
    pub(crate) message: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.path, self.message),
            None => write!(f, "{}: {}", self.path, self.message),
        }
    }
}

/// What's wrong with the YAML file at `source` with `text` and the `current` page beside it, or
/// `None` when the page is what the file renders.
pub(crate) fn check(source: &str, text: &str, current: Option<&str>) -> Option<Finding> {
    match rendered(source, text, current) {
        Err(problem) => Some(invalid(source, &problem)),
        Ok(page) if current != Some(page.as_str()) => Some(Finding {
            path: page_of(source),
            line: None,
            message: stale_message(source),
        }),
        Ok(_) => None,
    }
}

fn invalid(source: &str, problem: &Problem) -> Finding {
    Finding {
        path: source.to_owned(),
        line: Some(problem.line),
        message: format!("{}. {FIX}", problem.message),
    }
}

/// The page at `target` under `root`, or `None` when it doesn't exist.
fn current(root: &Path, target: &str) -> Result<Option<String>, String> {
    match fs::read_to_string(root.join(target)) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Couldn't read {target}: {error}.")),
    }
}

/// Whether `path`, relative to the root, is a page's YAML file: a `.yaml` file directly in a
/// service's folder under `docs/services`.
pub(crate) fn applies(path: &str) -> bool {
    path.strip_prefix(PAGES)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| {
            let parts: Vec<&str> = rest.split('/').collect();
            matches!(parts.as_slice(), [_, name] if Path::new(name).extension().is_some_and(|extension| extension == "yaml"))
        })
}

/// The Markdown page that the YAML file at `source` describes.
pub(crate) fn page_of(source: &str) -> String {
    format!("{}.md", source.trim_end_matches(".yaml"))
}

/// What to do about a problem in a YAML file.
const FIX: &str = "Fix the file and run `cargo xtask pages`.";

/// A problem in a YAML file, at a line of it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    pub(crate) line: usize,
    pub(crate) message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// The page that the YAML file at `source` with `text` renders, given the `current` page, or the
/// problem that stops it.
fn rendered(source: &str, text: &str, current: Option<&str>) -> Result<String, Problem> {
    let page = yaml::load(text).and_then(|document| Page::read(&document))?;
    let name = source.rsplit('/').next().unwrap_or(source);
    let coverage = if page.has_spec_coverage() {
        current.and_then(coverage_block)
    } else {
        None
    };
    Ok(page.render(name, coverage))
}

/// What to do about a page that differs from what its YAML file at `source` renders.
fn stale_message(source: &str) -> String {
    format!(
        "{} differs from what {source} renders. Make the change in {source} and run `cargo xtask pages`.",
        page_of(source)
    )
}

/// The text between the coverage markers of `page`, which `cargo xtask coverage` owns.
fn coverage_block(page: &str) -> Option<&str> {
    let marker = page.find(COVERAGE_START)? + COVERAGE_START.len();
    let start = marker + page.get(marker..)?.find('\n')? + 1;
    let end = start + page.get(start..)?.find(COVERAGE_END)?;
    page.get(start..end)
}

/// The YAML file of each page under `root`, relative to it, in path order. A workspace without
/// the folder has none.
fn sources(root: &Path) -> Result<Vec<String>, String> {
    if !root.join(PAGES).is_dir() {
        return Ok(Vec::new());
    }
    let listed = |folder: &Path| -> Result<Vec<PathBuf>, String> {
        let mut entries = fs::read_dir(folder)
            .and_then(|entries| {
                entries
                    .map(|entry| entry.map(|entry| entry.path()))
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|error| format!("Couldn't read {}: {error}.", folder.display()))?;
        entries.sort();
        Ok(entries)
    };
    let mut found = Vec::new();
    for folder in listed(&root.join(PAGES))? {
        if !folder.is_dir() {
            continue;
        }
        for file in listed(&folder)? {
            let (Some(service), Some(name)) = (
                folder.file_name().and_then(|name| name.to_str()),
                file.file_name().and_then(|name| name.to_str()),
            ) else {
                continue;
            };
            let path = format!("{PAGES}/{service}/{name}");
            if file.is_file() && applies(&path) {
                found.push(path);
            }
        }
    }
    Ok(found)
}

fn read(root: &Path, file: &str) -> Result<String, String> {
    fs::read_to_string(root.join(file)).map_err(|error| format!("Couldn't read {file}: {error}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_yaml_file_directly_in_a_service_folder_describes_a_page() {
        assert!(applies("docs/services/azure-devops/operations.yaml"));
        assert!(!applies("docs/services/services.yaml"));
        assert!(!applies("docs/services/graph/images/routes.yaml"));
        assert!(!applies("docs/services/graph/routes.md"));
        assert!(!applies("docs/other/graph/routes.yaml"));
        assert_eq!(
            page_of("docs/services/graph/routes.yaml"),
            "docs/services/graph/routes.md"
        );
    }

    #[test]
    fn a_problem_in_the_yaml_file_names_the_line() {
        assert_eq!(
            rendered("docs/services/graph/routes.yaml", "intro: []\n", None),
            Err(Problem {
                line: 1,
                message: "`title` is missing".to_owned()
            })
        );
    }

    #[test]
    fn the_page_keeps_the_table_that_the_coverage_task_wrote() {
        let source =
            "title: Vault\nintro:\n  - spec_coverage: The table that cargo xtask coverage writes\n";
        let current =
            "# Old\n\n<!-- operations:start -->\n| Operation |\n<!-- operations:end -->\n";
        let page = rendered("docs/services/vault/README.yaml", source, Some(current)).unwrap();
        assert!(
            page.ends_with("<!-- operations:start -->\n| Operation |\n<!-- operations:end -->\n"),
            "{page}"
        );
    }

    #[test]
    fn the_stale_message_says_where_to_make_the_change_and_what_to_run() {
        assert_eq!(
            stale_message("docs/services/azure-devops/operations.yaml"),
            "docs/services/azure-devops/operations.md differs from what docs/services/azure-devops/operations.yaml renders. Make the change in docs/services/azure-devops/operations.yaml and run `cargo xtask pages`."
        );
    }
}
