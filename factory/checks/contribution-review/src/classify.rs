//! Sorts changed paths into rule files, tests, documentation, code, and everything else, and
//! finds the package each path belongs to.

use std::collections::BTreeSet;

/// What a changed path is, for review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Class {
    /// The kind of rule the file sets for agents or contributors, if it sets one.
    pub rule: Option<&'static str>,
    /// What the file holds.
    pub kind: Kind,
}

/// What a file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A test, or test data under a `fixtures` directory.
    Test,
    /// Documentation.
    Docs,
    /// Program source.
    Code,
    /// Anything else, such as manifests, lockfiles, and data.
    Other,
}

/// Files that name a package directory.
const MANIFESTS: [&str; 5] = [
    "Cargo.toml",
    "package.json",
    "go.mod",
    "pyproject.toml",
    "pom.xml",
];

/// Extensions of program source.
const CODE: [&str; 24] = [
    "rs", "ps1", "psm1", "psd1", "sh", "bash", "py", "js", "mjs", "cjs", "ts", "tsx", "jsx", "go",
    "cs", "fs", "java", "kt", "c", "h", "cc", "cpp", "hpp", "rb",
];

/// Extensions of documentation.
const DOCS: [&str; 4] = ["md", "markdown", "rst", "adoc"];

/// Lint and toolchain settings, which set rules for all code in the repository.
const TOOL_RULES: [&str; 7] = [
    "clippy.toml",
    ".clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    "deny.toml",
    "rust-toolchain.toml",
    "rust-toolchain",
];

/// Files that GitHub reads from the repository root, `docs`, and `.github` to set rules for
/// contributors, matched without regard to case, with the kind of rule each sets.
const GUIDELINES: [(&str, &str); 3] = [
    ("contributing.md", "contributor guidelines"),
    ("code_of_conduct.md", "code of conduct"),
    ("security.md", "security policy"),
];

/// The name of a pull request template before its extension. GitHub ignores case in the name and
/// accepts any extension, such as `.md` or `.txt`.
const TEMPLATE: &str = "pull_request_template";

/// Classifies a repository-relative path with `/` separators. A rule file is program source when
/// it has a source extension, such as a hook script, and otherwise counts as neither a test nor
/// documentation: an agent definition doesn't document a code change.
pub fn classify(path: &str) -> Class {
    let rule = rule(path);
    let kind = match (rule, kind(path)) {
        (Some(_), Kind::Code) => Kind::Code,
        (Some(_), _) => Kind::Other,
        (None, kind) => kind,
    };
    Class { rule, kind }
}

/// What a path holds, judged by its directories, stem, and extension. The root `CHANGELOG.md`
/// holds release notes, which every change adds to, so it documents no package's code.
fn kind(path: &str) -> Kind {
    if path == "CHANGELOG.md" {
        return Kind::Other;
    }
    let (directories, name) = split(path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let extension = extension(name);
    if directories
        .iter()
        .any(|part| ["tests", "test", "scenarios", "fixtures"].contains(part))
        || ["_test", "_tests", ".test", ".spec"]
            .iter()
            .any(|suffix| stem.ends_with(suffix))
        || stem.starts_with("test_")
    {
        Kind::Test
    } else if directories.first() == Some(&"docs") || DOCS.contains(&extension.as_str()) {
        Kind::Docs
    } else if CODE.contains(&extension.as_str()) {
        Kind::Code
    } else {
        Kind::Other
    }
}

/// Names the kind of rule a path holds, or returns none when it holds no rule. Test data, such
/// as an agent definition under `tests` or `fixtures`, sets no rule, except `AGENTS.md`, which
/// agents read in any directory they work in.
fn rule(path: &str) -> Option<&'static str> {
    let (directories, name) = split(path);
    let under = |directory: &str| directories.contains(&directory);
    if name == "AGENTS.md" {
        Some("contributor instructions")
    } else if under("tests") || under("test") || under("fixtures") {
        None
    } else if path == ".github/copilot-instructions.md" || path.starts_with(".github/instructions/")
    {
        Some("agent instructions")
    } else if path.starts_with(".github/agents/")
        || name.ends_with(".agent.md")
        || (under("agents") && extension(name) == "md")
    {
        Some("agent definition")
    } else if under("skills") {
        Some("skill")
    } else if path.starts_with(".github/hooks/")
        || (directories.first() == Some(&"factory") && under("hooks"))
    {
        Some("agent hook")
    } else if name == "plugin.json"
        || path.starts_with(".github/plugin/")
        || under(".claude-plugin")
    {
        Some("plugin manifest")
    } else if name == "CODEOWNERS" {
        Some("code owners")
    } else if path.starts_with(".github/workflows/") {
        Some("CI workflow and its permissions")
    } else if path == "docs/design/principles.md" {
        Some("project principles")
    } else if path == "docs/design/values.md" {
        Some("project values")
    } else if TOOL_RULES.contains(&name) {
        Some("lint or toolchain rules")
    } else if name == ".editorconfig" {
        Some("editor settings")
    } else {
        guideline(&directories, name)
    }
}

/// Names the contributor rule a file sets when it's one GitHub reads: a guideline file or a pull
/// request template in the repository root, `docs`, or `.github`, or any file in an
/// `ISSUE_TEMPLATE` or `PULL_REQUEST_TEMPLATE` directory in one of those. The issue template
/// directory also holds `config.yml`, which configures the template chooser.
fn guideline(directories: &[&str], name: &str) -> Option<&'static str> {
    let read_by_github = |directories: &[&str]| matches!(directories, [] | ["docs" | ".github"]);
    match directories.split_last() {
        Some((last, parents))
            if last.eq_ignore_ascii_case("PULL_REQUEST_TEMPLATE") && read_by_github(parents) =>
        {
            Some("pull request template")
        }
        Some((last, parents))
            if last.eq_ignore_ascii_case("ISSUE_TEMPLATE") && read_by_github(parents) =>
        {
            Some("issue template")
        }
        _ if read_by_github(directories) => {
            let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
            if stem.eq_ignore_ascii_case(TEMPLATE) {
                return Some("pull request template");
            }
            GUIDELINES
                .iter()
                .find(|(file, _)| name.eq_ignore_ascii_case(file))
                .map(|(_, rule)| *rule)
        }
        _ => None,
    }
}

/// The extension of a file name in lowercase, or an empty string when it has none.
fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map_or("", |(_, extension)| extension)
        .to_ascii_lowercase()
}

/// Splits a path into its directory names and its file name.
fn split(path: &str) -> (Vec<&str>, &str) {
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    (parts, name)
}

/// The package directories in a revision: each directory that holds a manifest. The repository
/// root, `""`, is always a package.
pub fn packages(files: &[String]) -> BTreeSet<String> {
    let mut packages = BTreeSet::from([String::new()]);
    for file in files {
        let (directories, name) = split(file);
        if MANIFESTS.contains(&name) || name.ends_with(".csproj") {
            packages.insert(directories.join("/"));
        }
    }
    packages
}

/// The innermost package that contains `path`.
pub fn package_of<'a>(packages: &'a BTreeSet<String>, path: &str) -> &'a str {
    packages
        .iter()
        .filter(|package| contains(package, path))
        .max_by_key(|package| package.len())
        .map_or("", String::as_str)
}

/// Whether `path` lies inside the package directory `package`. Every path lies inside the
/// repository root.
pub fn contains(package: &str, path: &str) -> bool {
    package.is_empty()
        || path
            .strip_prefix(package)
            .is_some_and(|rest| rest.starts_with('/'))
}
