//! Writes the tables of each service page that has a YAML file beside it, for
//! `cargo xtask pages`.
//!
//! A YAML file in a service's folder under `docs/services`, such as
//! `docs/services/azure-devops/operations.yaml`, holds the status labels and the entries of the
//! page beside it, `operations.md`, grouped by kind, such as `operations`, each with its details.
//! The file of a folder's `README.md` is `reference.yaml` instead.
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
use std::path::{Component, Path, PathBuf};

use serde::de::DeserializeOwned;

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
        if let Some(finding) = irregular(root, &source)?.or(irregular(root, &target)?) {
            problems.push(finding.to_string());
            continue;
        }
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
            replace(&root.join(target), text)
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
        let target = page_of(&source);
        if let Some(finding) = irregular(root, &source)?.or(irregular(root, &target)?) {
            stale.push(finding.to_string());
            continue;
        }
        let current = current(root, &target)?;
        if let Some(finding) = check(&source, &read(root, &source)?, current.as_deref()) {
            stale.push(finding.to_string());
        }
    }
    Ok(stale)
}

/// A finding when `path`, relative to `root`, is or goes through a link, or isn't a regular file,
/// at the time of this check. A missing path is fine.
fn irregular(root: &Path, path: &str) -> Result<Option<Finding>, String> {
    let mut walked = String::new();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if !walked.is_empty() {
            walked.push('/');
        }
        walked.push_str(part);
        let kind = match fs::symlink_metadata(root.join(&walked)) {
            Ok(metadata) => metadata.file_type(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("Couldn't read {walked}: {error}.")),
        };
        let expected = if parts.peek().is_some() {
            kind.is_dir()
        } else {
            kind.is_file()
        };
        if !expected {
            return Ok(Some(Finding {
                path: walked,
                line: None,
                message:
                    "This is a link or isn't a regular file. Replace it with one in the workspace."
                        .to_owned(),
            }));
        }
    }
    Ok(None)
}

/// Fails with a finding when `path`, relative to `root`, is or goes through a link, or isn't a
/// regular file. A missing path is fine.
///
/// # Errors
///
/// Returns an error when a part of the path can't be read or when there is a finding.
pub(crate) fn regular(root: &Path, path: &str) -> Result<(), String> {
    match irregular(root, path)? {
        Some(finding) => Err(finding.to_string()),
        None => Ok(()),
    }
}

/// The path of the file `name` in the folder of `service` under `docs/services`, checked so that a
/// task may read or write it.
///
/// # Errors
///
/// Returns an error when `service` isn't the name of one folder, or when the file is or goes
/// through a link, or isn't a regular file.
pub(crate) fn page_path(root: &Path, service: &str, name: &str) -> Result<String, String> {
    let mut parts = Path::new(service).components();
    let one_folder = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(folder)), None) if folder == service
    );
    if !one_folder {
        return Err(format!(
            "`{service}` isn't the name of a folder in {PAGES}. Write one name without a `/`."
        ));
    }
    let source = format!("{PAGES}/{service}/{name}");
    regular(root, &source)?;
    Ok(source)
}

/// The path and text of the file `name` in the folder of `service` under `docs/services`, or `None`
/// when the folder has no such file.
///
/// # Errors
///
/// Returns an error when `service` isn't the name of one folder, or when the file can't be read, is
/// or goes through a link, or isn't a regular file.
pub(crate) fn page_file(
    root: &Path,
    service: &str,
    name: &str,
) -> Result<Option<(String, String)>, String> {
    let source = page_path(root, service, name)?;
    Ok(current(root, &source)?.map(|text| (source, text)))
}

/// The text of one YAML value, with what locates its lines in the file.
pub(crate) struct Text {
    /// The line the value starts on, counted from 1.
    pub(crate) line: usize,
    /// Whether each line of `markdown` is one line of the file, as in a `|` block. Other styles fold
    /// or escape line breaks, so only the value's first line is known.
    pub(crate) literal: bool,
    pub(crate) markdown: String,
}

/// Each value of the YAML file at `source`, decoded. A file that doesn't load has none, and the
/// pages task reports why.
pub(crate) fn texts(source: &str) -> Vec<Text> {
    fn walk(node: yaml::Node, found: &mut Vec<Text>) {
        match node.value {
            yaml::Value::Scalar(text) => found.push(Text {
                line: node.line,
                literal: node.literal,
                markdown: text,
            }),
            yaml::Value::List(items) => items.into_iter().for_each(|item| walk(item, found)),
            yaml::Value::Map(entries) => entries
                .into_iter()
                .for_each(|(_, value)| walk(value, found)),
        }
    }
    let mut found = Vec::new();
    if let Ok(document) = yaml::load(source) {
        walk(document, &mut found);
    }
    found
}

/// A finding for the page at `path` with `text` when it has table markers. The caller calls this
/// for a page that no YAML file holds the tables of, so that nothing would check them.
pub(crate) fn orphaned(path: &str, text: &str) -> Option<Finding> {
    let source = source_of(path);
    let problem = if page_of(&source) == path {
        format!("{source} doesn't exist. Restore the file or remove the markers.")
    } else {
        format!(
            "{source} holds the tables of {}. Rename the page or remove the markers.",
            page_of(&source)
        )
    };
    page::first_marker(text).map(|line| Finding {
        path: path.to_owned(),
        line: Some(line),
        message: format!("The page has table markers but {problem}"),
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
pub(crate) const README_SOURCE: &str = "reference.yaml";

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
        // A YAML file that is a link or a folder is there, and the task refuses it by name.
        let source = source_of(&path);
        if root.join(&source).symlink_metadata().is_ok() && page_of(&source) == path {
            continue;
        }
        match irregular(root, &path)? {
            Some(finding) => found.push(finding),
            None => found.extend(orphaned(&path, &read(root, &path)?)),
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

/// Puts a new file with `text` in the place of the file at `path`, with the same permissions, or
/// creates it when there is none. A write that fails leaves the file as it was, and another name for
/// the old file keeps its text. A symbolic link at `path` is replaced, and its target isn't written.
pub(crate) fn replace(path: &Path, text: &str) -> io::Result<()> {
    let permissions = match fs::metadata(path) {
        Ok(metadata) => Some(metadata.permissions()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let mut next = path.as_os_str().to_owned();
    next.push(format!(".{}.tmp", std::process::id()));
    // Fails on a file that is already there, which the task leaves alone.
    let mut file = fs::File::create_new(&next)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| permissions.map_or(Ok(()), |same| fs::set_permissions(&next, same)))
        .and_then(|()| fs::rename(&next, path));
    if written.is_err() {
        // The write's own error says more than a failure to remove the new file.
        let _ = fs::remove_file(&next);
    }
    written
}

/// The text of the file at `target` under `root`, or `None` when it doesn't exist.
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

/// The entries of the YAML file `text`, which is one list, each read as a `T`.
pub(crate) fn entries<T: DeserializeOwned>(text: &str) -> Result<Vec<T>, Problem> {
    let document = yaml::load(text)?;
    let problem = |line, message| Problem { line, message };
    let yaml::Value::List(items) = &document.value else {
        return Err(problem(
            document.line,
            "the file must hold one list".to_owned(),
        ));
    };
    items
        .iter()
        .map(|item| schema::entry(item).map_err(|message| problem(item.line, message)))
        .collect()
}

/// A method and path that a page's operations tables list, from an entry's `method` and `path` or
/// from its `also`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The line of the YAML file where the entry starts.
    pub(crate) line: usize,
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) status: Option<String>,
}

/// Each method and path in the operations tables of the YAML file `text`, in the order that the
/// page shows them. An entry without both, such as a grant type's, has none.
///
/// # Errors
///
/// Returns the first problem that stops `cargo xtask pages` from reading the file's tables.
pub(crate) fn listed(text: &str) -> Result<Vec<Listed>, Problem> {
    Ok(Tables::read(&yaml::load(text)?)?.listed())
}

/// The folder whose pages say how each operation behaves. Another service's table may give that in
/// the columns of its `contract` instead.
const BEHAVIOR_REQUIRED: &str = "docs/services/azure-devops/";

/// Refuses an entry of `document`'s operations tables that has no `behavior`.
fn behaviors(document: &yaml::Node) -> Result<(), Problem> {
    fn value<'a>(node: &'a yaml::Node, name: &str) -> Option<&'a yaml::Node> {
        let yaml::Value::Map(entries) = &node.value else {
            return None;
        };
        entries
            .iter()
            .find(|(key, _)| key.text() == Some(name))
            .map(|(_, value)| value)
    }
    let Some(yaml::Value::Map(tables)) = value(document, "operations").map(|node| &node.value)
    else {
        return Ok(());
    };
    for (_, table) in tables {
        let Some(yaml::Value::List(items)) = value(table, "items").map(|node| &node.value) else {
            continue;
        };
        if let Some(item) = items.iter().find(|item| value(item, "behavior").is_none()) {
            return Err(Problem {
                line: item.line,
                message: "an Azure DevOps operation needs a `behavior`".to_owned(),
            });
        }
    }
    Ok(())
}

/// The `current` page with the tables of the YAML file at `source` with `text`, or what stops the
/// task from writing them.
fn rendered(source: &str, text: &str, current: Option<&str>) -> Result<String, Finding> {
    let target = page_of(source);
    let expected = source_of(&target);
    if expected != source {
        return Err(Finding {
            path: source.to_owned(),
            line: Some(1),
            message: format!(
                "The tables of {target} come from {expected}. Move these entries there and remove this file."
            ),
        });
    }
    let tables = yaml::load(text)
        .and_then(|document| {
            if source.starts_with(BEHAVIOR_REQUIRED) {
                behaviors(&document)?;
            }
            Tables::read(&document)
        })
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
            if wanted(&path) {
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
    use crate::scratch::Scratch;

    #[test]
    fn a_replaced_file_is_created_when_missing_and_leaves_nothing_else_behind() {
        let scratch = Scratch::new("xtask", "replace");
        let folder = scratch.path("folder");
        fs::create_dir_all(&folder).expect("the folder is made");
        let file = folder.join("page.md");
        for text in ["first", "second"] {
            replace(&file, text).expect("the file is written");
            assert_eq!(fs::read_to_string(&file).expect("the file is there"), text);
        }
        // A folder can't be replaced with a file, so the rename fails.
        let taken = folder.join("taken");
        fs::create_dir_all(taken.join("inside")).expect("the folder is made");
        replace(&taken, "text").expect_err("a folder isn't replaced");
        let mut names: Vec<_> = fs::read_dir(&folder)
            .expect("the folder is read")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["page.md", "taken"]);
    }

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
