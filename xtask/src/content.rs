//! Checks rules about the repository's text content, as the `content` step of
//! `cargo xtask lint`, or as `cargo xtask lint --staged` before a commit.
//!
//! The full check lists every file that Git tracks and reads, from the working
//! tree, each one that a rule covers. The staged check lists only the files
//! staged for the next commit and reads them from the index, so unstaged edits
//! don't change its result. Both read the repository that contains the current
//! directory, and neither uses the network. The full check also fails on a
//! generated page that differs from what its sources give.

mod authority;
mod boundary;
mod cell_length;
mod cloud_names;
mod constants;
mod final_newline;
pub(crate) mod layout;
mod links;
mod owners;
mod pictures;
mod pins;
mod pipes;
mod pull_links;
mod registries;
mod scripts;
mod service_icons;
pub(crate) mod service_pages;
mod tables;
pub(crate) mod test_links;
mod versions;
mod wording;

pub(crate) use links::linked;

use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::coverage::{COVERAGE, SERVICES};
use crate::{operations, succeeded};

const USAGE: &str = "Usage: cargo xtask lint-content [--staged]";

/// Which files the rules read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Every tracked file, as the working tree holds it.
    Tree,
    /// Each file staged for the next commit, as the index holds it.
    Staged,
}

/// One problem that a rule found in a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    path: String,
    /// The line the problem is on, counted from 1.
    line: usize,
    message: String,
}

impl Finding {
    fn error(path: &str, line: usize, message: impl Into<String>) -> Self {
        Self {
            path: path.to_owned(),
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error: {}:{}: {}", self.path, self.line, self.message)
    }
}

/// Checks the content of every tracked file, or with `--staged`, of each
/// staged file.
///
/// # Errors
///
/// Returns an error when an argument is unknown, Git can't list or read the
/// files, or a rule finds a problem.
pub(crate) fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let scope = match (args.next(), args.next()) {
        (None, None) => Scope::Tree,
        (Some(flag), None) if flag == "--staged" => Scope::Staged,
        _ => return Err(USAGE.into()),
    };
    report(&repository()?, scope, &mut io::stdout())
}

/// Prints every finding and a summary line, and fails when there is a finding.
fn report(root: &Path, scope: Scope, out: &mut impl Write) -> Result<(), Box<dyn Error>> {
    let findings = check(root, scope)?;
    for finding in &findings {
        writeln!(out, "{finding}")?;
    }
    let files = match scope {
        Scope::Tree => "tracked",
        Scope::Staged => "staged",
    };
    if findings.is_empty() {
        writeln!(out, "The {files} files pass the content rules.")?;
        Ok(())
    } else {
        Err(format!(
            "The {files} files break the content rules in {}.",
            count(findings.len(), "place")
        )
        .into())
    }
}

fn count(number: usize, noun: &str) -> String {
    if number == 1 {
        format!("1 {noun}")
    } else {
        format!("{number} {noun}s")
    }
}

/// The findings of the rules that read a source file or a page: the pinned source rule, the named
/// pipe rule, and the pull request link rule.
fn source_rules(path: &str, text: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    if pins::applies(path) {
        findings.extend(pins::check(path, text));
    }
    if pipes::applies(path) {
        findings.extend(pipes::check(path, text));
    }
    if pull_links::applies(path) {
        findings.extend(pull_links::check(path, text));
    }
    findings
}

/// The files that may turn authority validation off. The list names this repository's files, so a
/// repository without the list's file allows none. The staged check reads that file from the index,
/// staged or not.
fn allowed(root: &Path, scope: Scope) -> Result<&'static [authority::Allowed], Box<dyn Error>> {
    Ok(if read(root, scope, authority::LIST)?.is_some() {
        authority::ALLOWED
    } else {
        &[]
    })
}

/// Runs the full check's rules on the script and authority lists, manifests, owners, and generated
/// pages, which the staged check doesn't see whole.
fn workspace(root: &Path, paths: &[String]) -> Result<Vec<Finding>, Box<dyn Error>> {
    let scope = Scope::Tree;
    let mut findings = Vec::new();
    // The list names this repository's scripts, so a repository without the list's file has nothing
    // to compare.
    if paths.iter().any(|path| path == scripts::LIST) {
        findings.extend(scripts::stale(paths));
    }
    findings.extend(layout(root, scope, paths)?);
    findings.extend(generated_pages(root, scope, paths)?);
    findings.extend(authority::stale(paths));
    findings.extend(authority_projects(root, paths)?);
    if paths.iter().any(|path| pictures::applies(path)) {
        findings.extend(pictures::check(root, paths)?);
    }
    // The registry gives each test file its owner. A repository without one has none to check.
    if paths.iter().any(|path| path == owners::REGISTRY)
        && let Some(registry) = read(root, scope, owners::REGISTRY)?
    {
        findings.extend(owners::check(paths, &String::from_utf8_lossy(&registry)));
    }
    findings.extend(service_pages::check_all(root, paths)?);
    // A service build writes the coverage table and a later step writes the services page's rows,
    // so the staged check would refuse the commit that the build must make.
    if paths.iter().any(|path| path == SERVICES)
        && let Some(page) = read(root, scope, SERVICES)?
    {
        let coverage = read(root, scope, COVERAGE)?.unwrap_or_default();
        findings.extend(service_icons::check(
            SERVICES,
            &String::from_utf8_lossy(&page),
            &String::from_utf8_lossy(&coverage),
        ));
    }
    // A repository without a generated page has none to compare.
    let generated = crate::pages::PAGES
        .iter()
        .filter(|page| paths.iter().any(|path| path == page.path));
    for (path, message) in crate::pages::stale(root, generated)? {
        findings.push(Finding::error(path, 1, message));
    }
    Ok(findings)
}

/// Checks that the C# project beside each listed C# test compiles its settings only for tests. The
/// list names this repository's files, so a repository without the list's file has none to check.
fn authority_projects(root: &Path, paths: &[String]) -> Result<Vec<Finding>, Box<dyn Error>> {
    if !paths.iter().any(|path| path == authority::LIST) {
        return Ok(Vec::new());
    }
    let mut projects = Vec::new();
    for project in authority::projects(authority::ALLOWED, paths) {
        if let Some(bytes) = read(root, Scope::Tree, project)? {
            projects.push((project, String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    Ok(authority::check_projects(
        authority::ALLOWED,
        paths,
        &projects,
    ))
}

/// Runs every rule on the files that `scope` selects in the repository at
/// `root`.
fn check(root: &Path, scope: Scope) -> Result<Vec<Finding>, Box<dyn Error>> {
    // The rules and their findings name files as text, so they skip a path
    // that isn't UTF-8.
    let paths: Vec<String> = paths(root, scope)?
        .into_iter()
        .filter_map(|path| String::from_utf8(path).ok())
        .collect();
    let editorconfig = read(root, scope, final_newline::EDITORCONFIG)?.unwrap_or_default();
    let sections = final_newline::sections(&String::from_utf8_lossy(&editorconfig))?;
    let exempt = exempt(root, scope, &paths)?;
    let allowed = allowed(root, scope)?;
    let mut findings = Vec::new();
    if scope == Scope::Tree {
        findings.extend(workspace(root, &paths)?);
    } else {
        findings.extend(service_pages::check_staged(root, &paths)?);
    }
    // A link names another file, which the staged check may not see, so only
    // the full check reads the links, after it has every page.
    let mut pages = BTreeMap::new();
    let mut sources = BTreeMap::new();
    let mut versions = versions::Rule::new();
    for path in &paths {
        // A name alone makes a script, even a symbolic link that the other
        // rules don't read.
        findings.extend(scripts::check(path, None));
        let newline = final_newline::required(&sections, path) && !exempt.contains(path);
        let documentation = wording::applies(path) || operations::applies(path);
        let shebang = scripts::needs_contents(path);
        let linked = scope == Scope::Tree && (links::applies(path) || operations::applies(path));
        let source = pins::applies(path) || pipes::applies(path) || pull_links::applies(path);
        // The cloud name rule finds a test module's file from the file that
        // declares it, which the staged check may not see.
        let product = scope == Scope::Tree && cloud_names::applies(path);
        let registry = registries::applies(path);
        let tabled = tables::applies(path);
        let version = versions::applies(path);
        let validated = authority::applies(path);
        let textual = documentation
            || linked
            || source
            || product
            || registry
            || tabled
            || version
            || validated;
        if !newline && !shebang && !textual {
            continue;
        }
        let Some(bytes) = read(root, scope, path)? else {
            continue;
        };
        if shebang {
            findings.extend(scripts::check(path, Some(&bytes)));
        }
        if newline {
            findings.extend(final_newline::check(path, &bytes));
        }
        if !textual {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if validated {
            findings.extend(authority::check(path, &text, allowed));
        }
        findings.extend(registries::check(path, &text));
        if version {
            findings.extend(versions.check(path, &text));
        }
        if documentation {
            findings.extend(wording::check(path, &text));
        }
        if source {
            findings.extend(source_rules(path, &text));
        }
        if tabled {
            findings.extend(tables::check(path, &text));
            findings.extend(cell_length::check(path, &text));
        }
        if product {
            sources.insert(path.clone(), text.to_string());
        }
        if linked {
            pages.insert(path.clone(), text.into_owned());
        }
    }
    // Only the full check reads every file that may need an entry.
    if scope == Scope::Tree && paths.iter().any(|path| path == versions::LIST) {
        findings.extend(versions.stale());
    }
    findings.extend(links::check(&paths, &pages));
    // The cloud name rule tells each crate's target roots from its manifest, and follows the
    // module declarations of the Rust files outside `src` that production builds compile.
    let mut manifests = BTreeMap::new();
    let mut outside = BTreeMap::new();
    if scope == Scope::Tree {
        for path in &paths {
            let map = if cloud_names::is_manifest(path) {
                &mut manifests
            } else if cloud_names::is_outside_source(path) {
                &mut outside
            } else {
                continue;
            };
            if let Some(bytes) = read(root, scope, path)? {
                map.insert(path.clone(), String::from_utf8_lossy(&bytes).into_owned());
            }
        }
    }
    findings.extend(cloud_names::check(&sources, &manifests, &outside));
    Ok(findings)
}

/// A finding for each page whose tables differ from what its YAML file gives, and for each page or
/// YAML file that stops the tables from being written.
fn generated_pages(
    root: &Path,
    scope: Scope,
    paths: &[String],
) -> Result<Vec<Finding>, Box<dyn Error>> {
    let mut findings = Vec::new();
    for source in paths.iter().filter(|path| operations::applies(path)) {
        let Some(text) = read(root, scope, source)? else {
            continue;
        };
        let target = operations::page_of(source);
        let current =
            read(root, scope, &target)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        if let Some(finding) =
            operations::check(source, &String::from_utf8_lossy(&text), current.as_deref())
        {
            findings.push(Finding::error(
                &finding.path,
                finding.line.unwrap_or(1),
                finding.message,
            ));
        }
    }
    for page in paths.iter().filter(|path| operations::is_page(path)) {
        let source = operations::source_of(page);
        // A file such as `reference.md` has a YAML file that holds another page's tables.
        if operations::page_of(&source) == *page && read(root, scope, &source)?.is_some() {
            continue;
        }
        let Some(text) = read(root, scope, page)? else {
            continue;
        };
        if let Some(finding) = operations::orphaned(page, &String::from_utf8_lossy(&text)) {
            findings.push(Finding::error(
                &finding.path,
                finding.line.unwrap_or(1),
                finding.message,
            ));
        }
    }
    Ok(findings)
}

/// Runs the layout and crate boundary rules on the root workspace's members. A repository without a
/// root manifest has no workspace to check.
fn layout(root: &Path, scope: Scope, paths: &[String]) -> Result<Vec<Finding>, Box<dyn Error>> {
    let text = |path: &str| -> Result<Option<String>, Box<dyn Error>> {
        Ok(read(root, scope, path)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    };
    if !paths.iter().any(|path| path == layout::ROOT) {
        return Ok(Vec::new());
    }
    let Some(workspace) = text(layout::ROOT)? else {
        return Ok(Vec::new());
    };
    let workspace = match layout::parse(layout::ROOT, &workspace) {
        Ok(workspace) => workspace,
        Err(finding) => return Ok(vec![finding]),
    };
    let members = layout::Members::read(&workspace);
    let mut findings = Vec::new();
    let mut manifests = Vec::new();
    let mut mains = BTreeMap::new();
    for path in paths {
        if !members.contains(path) {
            continue;
        }
        let Some(manifest) = text(path)? else {
            continue;
        };
        match layout::parse(path, &manifest) {
            // A member with a workspace table is a workspace of its own.
            Ok(table) if table.contains_key("workspace") => {}
            Ok(table) => manifests.push(layout::Manifest {
                path: path.clone(),
                text: manifest,
                table,
            }),
            Err(finding) => findings.push(finding),
        }
    }
    for manifest in &manifests {
        let main = manifest.path.replace("Cargo.toml", "tests/main.rs");
        if paths.contains(&main)
            && let Some(source) = text(&main)?
        {
            mains.insert(main, source);
        }
    }
    findings.extend(layout::dependencies(&workspace, &manifests));
    findings.extend(layout::tests(&manifests, &mains, paths));
    findings.extend(boundary::check(&workspace, &manifests, paths, text)?);
    Ok(findings)
}

/// Returns the paths that the final newline rule skips: binary files
/// (`-text`), byte-for-byte copies (`-whitespace`), and generated files
/// (`linguist-generated`).
fn exempt(root: &Path, scope: Scope, paths: &[String]) -> Result<HashSet<String>, Box<dyn Error>> {
    let mut command = git(root);
    command.arg("check-attr").arg("-z").arg("--stdin");
    if scope == Scope::Staged {
        command.arg("--cached");
    }
    let mut child = command
        .args(["text", "whitespace", "linguist-generated"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("git check-attr has no standard input")?;
    let input = paths.join("\0");
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output()?;
    writer
        .join()
        .map_err(|panic| format!("writing to git check-attr panicked: {panic:?}"))??;
    let text = succeeded(output, "git check-attr")?;
    let fields: Vec<&str> = text.split('\0').collect();
    Ok(fields
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|[_, attribute, value]| {
            matches!(
                (*attribute, *value),
                ("text" | "whitespace", "unset") | ("linguist-generated", "set" | "true")
            )
        })
        .map(|[path, _, _]| (*path).to_owned())
        .collect())
}

/// Returns the top directory of the repository that contains the current
/// directory.
pub(crate) fn repository() -> Result<PathBuf, Box<dyn Error>> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    Ok(PathBuf::from(
        succeeded(output, "git rev-parse --show-toplevel")?.trim_end(),
    ))
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root);
    command
}

/// Lists the selected files by their paths from the repository root. The paths
/// stay bytes, because Git allows a name that isn't UTF-8.
fn paths(root: &Path, scope: Scope) -> Result<Vec<Vec<u8>>, Box<dyn Error>> {
    let args: &[&str] = match scope {
        Scope::Tree => &["ls-files", "-z"],
        Scope::Staged => &[
            "diff",
            "--cached",
            "--name-only",
            "-z",
            "--diff-filter=ACMRT",
        ],
    };
    let output = git(root).args(args).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "git {} failed with {}:\n{stderr}",
            args.join(" "),
            output.status
        )
        .into());
    }
    Ok(output
        .stdout
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}

/// Reads a regular file, or returns `None` when the working tree or the index
/// doesn't have it, or has a symbolic link or a submodule at its path.
fn read(root: &Path, scope: Scope, path: &str) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    match scope {
        Scope::Tree => {
            let file = root.join(path);
            match fs::symlink_metadata(&file) {
                Ok(metadata) if !metadata.is_file() => return Ok(None),
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(format!("could not read {path}: {error}").into()),
                Ok(_) => {}
            }
            fs::read(&file)
                .map(Some)
                .map_err(|error| format!("could not read {path}: {error}").into())
        }
        Scope::Staged => {
            // Each entry is `<mode> <object> <stage>\t<path>`; none means the
            // index doesn't have the file, and a Git failure is an error.
            let entry = git(root)
                .args(["ls-files", "--stage", "-z", "--"])
                .arg(format!(":(literal){path}"))
                .output()?;
            let entry = succeeded(entry, &format!("git ls-files --stage -- {path}"))?;
            let mut fields = entry.split(' ');
            let (Some(mode), Some(blob)) = (fields.next(), fields.next()) else {
                return Ok(None);
            };
            if !mode.starts_with("100") {
                return Ok(None);
            }
            let output = git(root).args(["cat-file", "blob", blob]).output()?;
            if output.status.success() {
                Ok(Some(output.stdout))
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Err(format!(
                    "git cat-file blob :{path} failed with {}:\n{stderr}",
                    output.status
                )
                .into())
            }
        }
    }
}
