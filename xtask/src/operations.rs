//! Writes the tables of each service page that has a YAML file beside it, for
//! `cargo xtask pages`.
//!
//! A YAML file in a service's folder under `docs/services`, such as
//! `docs/services/azure-devops/operations.yaml`, holds the status labels and the entries of the
//! page beside it, `operations.md`, grouped by kind, such as `operations`, each with its details.
//! The page is written by hand. The task writes only the tables between its markers, where each
//! table shows one line per entry with a link to the entry in the YAML file. `cargo xtask pages --check` fails on each page
//! whose tables differ from what its YAML file gives, and `cargo xtask lint-content` runs the same
//! check.

mod page;
mod schema;
mod yaml;

use std::error::Error;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use self::page::{Tables, Unfilled};

/// The folder that holds a folder for each service's pages.
const PAGES: &str = "docs/services";

/// Writes each service page under `root` whose tables differ from what its YAML file gives, and
/// prints one line for each page, `Wrote <page>.` or `<page> is current.`
///
/// # Errors
///
/// Returns an error that lists every page or YAML file whose tables the task can't write, before
/// it writes any page, or says what it couldn't read or write.
pub(crate) fn write(root: &Path, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let mut problems: Vec<String> = orphans(root)?.iter().map(Finding::to_string).collect();
    let mut pages = Vec::new();
    for source in sources(root)? {
        let target = page_of(&source);
        let current = current(root, &target)?;
        match rendered(&source, &read(root, &source)?, current.as_deref()) {
            Err(finding) => problems.push(finding.to_string()),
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

/// A line for each service page under `root` whose tables differ from what its YAML file gives,
/// and for each page or YAML file that stops the tables from being written, with what to do.
///
/// # Errors
///
/// Returns an error that says which file the task couldn't read.
pub(crate) fn stale(root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut stale: Vec<String> = orphans(root)?.iter().map(Finding::to_string).collect();
    for source in sources(root)? {
        let current = current(root, &page_of(&source))?;
        if let Some(finding) = check(&source, &read(root, &source)?, current.as_deref()) {
            stale.push(finding.to_string());
        }
    }
    Ok(stale)
}

/// A finding for the page at `path` with `text` when it has table markers. The caller calls this
/// for a page whose YAML file doesn't exist, whose tables nothing would check.
pub(crate) fn orphaned(path: &str, text: &str) -> Option<Finding> {
    page::first_marker(text).map(|line| Finding {
        path: path.to_owned(),
        line: Some(line),
        message: format!(
            "The page has table markers but {} doesn't exist. Restore the file or remove the markers.",
            source_of(path)
        ),
    })
}

/// Whether `path` is a page that can have tables: a `.md` file directly in a service's folder.
pub(crate) fn is_page(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "md")
        && applies(&source_of(path))
}

/// The name of the YAML file of a folder's `README.md`, which holds data and isn't a readme. The
/// file of any other page has the page's name.
const README_SOURCE: &str = "reference.yaml";

/// The YAML file that holds the tables of the page at `path`.
pub(crate) fn source_of(path: &str) -> String {
    match path.strip_suffix("/README.md") {
        Some(folder) => format!("{folder}/{README_SOURCE}"),
        None => format!("{}.yaml", path.trim_end_matches(".md")),
    }
}

/// A finding for each service page under `root` that has table markers and no YAML file.
fn orphans(root: &Path) -> Result<Vec<Finding>, String> {
    let mut found = Vec::new();
    for path in files(root, is_page)? {
        let source = source_of(&path);
        if !root.join(&source).is_file() || page_of(&source) != path {
            found.extend(orphaned(&path, &read(root, &path)?));
        }
    }
    Ok(found)
}

/// A problem in a page or its YAML file, or a page with stale tables.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    /// The file to change.
    pub(crate) path: String,
    /// The line of the file that has the problem, or `None` for a stale or missing page.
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
/// `None` when the page's tables are what the file gives.
pub(crate) fn check(source: &str, text: &str, current: Option<&str>) -> Option<Finding> {
    match rendered(source, text, current) {
        Err(finding) => Some(finding),
        Ok(page) if current != Some(page.as_str()) => Some(Finding {
            path: page_of(source),
            line: None,
            message: stale_message(source),
        }),
        Ok(_) => None,
    }
}

fn invalid(path: &str, problem: &Problem) -> Finding {
    Finding {
        path: path.to_owned(),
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

/// Whether `path`, relative to the root, is the YAML file of a page's tables: a `.yaml` file directly in a
/// service's folder under `docs/services`.
pub(crate) fn applies(path: &str) -> bool {
    path.strip_prefix(PAGES)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| {
            let parts: Vec<&str> = rest.split('/').collect();
            matches!(parts.as_slice(), [_, name] if Path::new(name).extension().is_some_and(|extension| extension == "yaml"))
        })
}

/// The Markdown page whose tables the YAML file at `source` holds.
pub(crate) fn page_of(source: &str) -> String {
    match source
        .strip_suffix(README_SOURCE)
        .and_then(|folder| folder.strip_suffix('/'))
    {
        Some(folder) => format!("{folder}/README.md"),
        None => format!("{}.md", source.trim_end_matches(".yaml")),
    }
}

/// What to do about a problem in a page or its YAML file.
const FIX: &str = "Fix it and run `cargo xtask pages`.";

/// A problem at a line of a page or its YAML file.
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

/// The `current` page with the tables of the YAML file at `source` with `text`, or what stops the
/// task from writing them.
fn rendered(source: &str, text: &str, current: Option<&str>) -> Result<String, Finding> {
    let tables = yaml::load(text)
        .and_then(|document| Tables::read(&document))
        .map_err(|problem| invalid(source, &problem))?;
    let target = page_of(source);
    let Some(current) = current else {
        return Err(Finding {
            message: format!(
                "{target} is missing. Write the page with markers for each table of {source}."
            ),
            path: target,
            line: None,
        });
    };
    let name = source.rsplit('/').next().unwrap_or(source);
    tables
        .fill(current, name, &target)
        .map_err(|unfilled| match unfilled {
            Unfilled::Page(problem) => invalid(&target, &problem),
            Unfilled::Source(problem) => invalid(source, &problem),
        })
}

/// What to do about a page whose tables differ from what the YAML file at `source` gives.
fn stale_message(source: &str) -> String {
    format!(
        "The tables differ from what {source} gives. Make the change in {source} and run `cargo xtask pages`."
    )
}

/// The YAML file of each page under `root`, relative to it, in path order. A workspace without
/// the folder has none.
fn sources(root: &Path) -> Result<Vec<String>, String> {
    files(root, applies)
}

/// Each file in a service's folder under `root` that `wanted` accepts, relative to `root`, in
/// path order.
fn files(root: &Path, wanted: fn(&str) -> bool) -> Result<Vec<String>, String> {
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
            if file.is_file() && wanted(&path) {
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
    fn a_readme_takes_its_tables_from_reference_yaml() {
        let (page, source) = (
            "docs/services/graph/README.md",
            "docs/services/graph/reference.yaml",
        );
        assert_eq!(source_of(page), source);
        assert_eq!(page_of(source), page);
        assert_eq!(
            page_of("docs/services/graph/api-reference.yaml"),
            "docs/services/graph/api-reference.md"
        );
    }

    #[test]
    fn a_problem_names_the_file_and_line_and_a_missing_page_is_reported() {
        let source = "docs/services/graph/routes.yaml";
        let finding = |text, current| {
            check(source, text, current)
                .expect("there is a finding")
                .to_string()
        };
        assert_eq!(
            finding("operations: []\n", Some("")),
            "docs/services/graph/routes.yaml:1: `operations` maps each table's name to its entries. Fix it and run `cargo xtask pages`."
        );
        assert_eq!(
            finding("operations: {}\n", Some("<!-- table:a:start -->\n")),
            "docs/services/graph/routes.md:1: routes.yaml has no table named `a`. Fix it and run `cargo xtask pages`."
        );
        assert_eq!(
            finding("operations: {}\n", None),
            "docs/services/graph/routes.md: docs/services/graph/routes.md is missing. Write the page with markers for each table of docs/services/graph/routes.yaml."
        );
        assert_eq!(check(source, "operations: {}\n", Some("# Routes\n")), None);
    }

    #[test]
    fn the_stale_message_says_where_to_make_the_change_and_what_to_run() {
        assert_eq!(
            stale_message("docs/services/azure-devops/operations.yaml"),
            "The tables differ from what docs/services/azure-devops/operations.yaml gives. Make the change in docs/services/azure-devops/operations.yaml and run `cargo xtask pages`."
        );
    }
}
