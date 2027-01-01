//! The layout rules, which keep the workspace cheap to build and test as crates and tests are
//! added. Each one compares several files, so only the full check runs them.
//!
//! - An external crate has its version in the root manifest's `[workspace.dependencies]` once two
//!   manifests use it, and each member then says `workspace = true`.
//! - A crate that builds its integration tests as one `tests/main.rs` declares every other test
//!   file there as a module. Cargo builds a separate executable for each test file it finds
//!   itself, and with `autotests` off it never builds a file that nothing declares.
//!
//! A member that is a workspace of its own, or that the root excludes, isn't checked.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use toml::{Table, Value};

use super::Finding;

/// The root manifest, which holds the shared versions.
pub(super) const ROOT: &str = "Cargo.toml";

const TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// The folders of the root workspace, as its manifest lists them.
#[derive(Debug, Default)]
pub(crate) struct Members {
    members: Vec<String>,
    exclude: Vec<String>,
}

impl Members {
    /// Reads `members` and `exclude` from the root manifest `root`. A manifest without a workspace
    /// has none.
    pub(crate) fn read(root: &Table) -> Self {
        let list = |key: &str| {
            root.get("workspace")
                .and_then(|workspace| workspace.get(key))
                .and_then(Value::as_array)
                .map(|folders| {
                    folders
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        Self {
            members: list("members"),
            exclude: list("exclude"),
        }
    }

    /// The folder of each member under `root`, in path order: each listed folder and each folder
    /// one level under a `folder/*` entry that has a manifest, without the excluded folders.
    pub(crate) fn folders(&self, root: &Path) -> io::Result<Vec<String>> {
        let mut folders = Vec::new();
        for member in &self.members {
            match member.strip_suffix("/*") {
                Some(parent) => {
                    for entry in fs::read_dir(root.join(parent))? {
                        folders.push(format!("{parent}/{}", entry?.file_name().to_string_lossy()));
                    }
                }
                None => folders.push(member.clone()),
            }
        }
        folders.retain(|folder| {
            let manifest = format!("{folder}/Cargo.toml");
            root.join(&manifest).is_file() && self.contains(&manifest)
        });
        folders.sort();
        folders.dedup();
        Ok(folders)
    }

    /// Each excluded folder under `root` that holds a crate's manifest, in the order the root
    /// manifest lists them.
    pub(crate) fn excluded(&self, root: &Path) -> Vec<String> {
        self.exclude
            .iter()
            .filter(|folder| root.join(folder).join("Cargo.toml").is_file())
            .cloned()
            .collect()
    }

    /// Whether `path` is the manifest of a member: in a listed folder, or one level under a
    /// `folder/*` entry, and not in an excluded folder.
    pub(super) fn contains(&self, path: &str) -> bool {
        let Some(directory) = path.strip_suffix("/Cargo.toml") else {
            return false;
        };
        let under = |parent: &str| {
            directory
                .strip_prefix(parent)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        if self.exclude.iter().any(|excluded| under(excluded)) {
            return false;
        }
        self.members
            .iter()
            .any(|member| match member.strip_suffix("/*") {
                Some(parent) => directory
                    .strip_prefix(parent)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .is_some_and(|name| !name.contains('/')),
                None => member == directory,
            })
    }
}

/// Parses the manifest at `path`, or says why the layout rules can't read it.
pub(super) fn parse(path: &str, text: &str) -> Result<Table, Finding> {
    text.parse::<Table>().map_err(|error| {
        Finding::error(
            path,
            1,
            format!(
                "The layout rules can't read this manifest: {}",
                error.message()
            ),
        )
    })
}

/// A member's manifest: its path, its text, and the text parsed.
pub(super) struct Manifest {
    pub(super) path: String,
    pub(super) text: String,
    pub(super) table: Table,
}

/// Finds each external crate that a member pins itself although the root manifest pins it, or
/// although another member pins it too.
pub(super) fn dependencies(root: &Table, manifests: &[Manifest]) -> Vec<Finding> {
    let shared: BTreeSet<&str> = root
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(Value::as_table)
        .map(|table| table.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let mut pins: BTreeMap<String, Vec<(&Manifest, usize)>> = BTreeMap::new();
    for manifest in manifests {
        for (package, key) in pinned(&manifest.table) {
            let line = line_of(&manifest.text, &key);
            let users = pins.entry(package).or_default();
            if !users.iter().any(|(user, _)| user.path == manifest.path) {
                users.push((manifest, line));
            }
        }
    }
    let mut findings = Vec::new();
    for (name, users) in &pins {
        let message = if shared.contains(name.as_str()) {
            format!(
                "{name} has its version in [workspace.dependencies] of {ROOT}. Write `{name} = {{ workspace = true }}` here, with this crate's own features."
            )
        } else if users.len() > 1 {
            format!(
                "{} manifests pin a version of {name}. Move the version to [workspace.dependencies] in {ROOT}, and write `{name} = {{ workspace = true }}` in each one.",
                users.len()
            )
        } else {
            continue;
        };
        for (manifest, line) in users {
            findings.push(Finding::error(&manifest.path, *line, message.clone()));
        }
    }
    findings.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    findings
}

/// The external crates that `manifest` gives a version or a source itself: every dependency that
/// neither inherits from the workspace nor names a path. Each one is the package's name, which
/// `package` gives when the dependency is renamed, and the key it is written under.
fn pinned(manifest: &Table) -> Vec<(String, String)> {
    let mut tables: Vec<&Table> = vec![manifest];
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        tables.extend(targets.values().filter_map(Value::as_table));
    }
    tables
        .into_iter()
        .flat_map(|table| TABLES.iter().filter_map(|name| table.get(*name)))
        .filter_map(Value::as_table)
        .flat_map(|dependencies| dependencies.iter())
        .filter_map(|(key, dependency)| {
            let entry = dependency.as_table();
            let local = entry.is_some_and(|entry| {
                entry.contains_key("path")
                    || entry.get("workspace").and_then(Value::as_bool) == Some(true)
            });
            let package = entry
                .and_then(|entry| entry.get("package"))
                .and_then(Value::as_str)
                .unwrap_or(key);
            (!local).then(|| (package.to_owned(), key.clone()))
        })
        .collect()
}

/// The line in a dependency table of `manifest` that starts the dependency written under `key`,
/// or the first line.
pub(super) fn line_of(manifest: &str, key: &str) -> usize {
    let mut dependencies = false;
    for (index, line) in manifest.lines().enumerate() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_end_matches(']').trim();
            if header.ends_with(&format!("dependencies.{key}")) {
                return index + 1;
            }
            dependencies = header.ends_with("dependencies");
        } else if dependencies && let Some((written, _)) = line.split_once('=') {
            let written = written.trim().trim_matches(['"', '\'']);
            if written == key
                || written
                    .strip_prefix(key)
                    .is_some_and(|rest| rest.starts_with('.'))
            {
                return index + 1;
            }
        }
    }
    1
}

/// Finds each test file that sits beside a crate's `tests/main.rs` and is neither a module of it
/// nor a test target of its own. With `autotests` off, nothing builds such a file. Otherwise it
/// is one more executable to link. `mains` holds the text of each tracked `tests/main.rs` by path,
/// and `paths` every tracked file.
pub(super) fn tests(
    manifests: &[Manifest],
    mains: &BTreeMap<String, String>,
    paths: &[String],
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for manifest in manifests {
        let Some(directory) = manifest.path.strip_suffix("Cargo.toml") else {
            continue;
        };
        let tests = format!("{directory}tests/");
        let main = format!("{tests}main.rs");
        let Some(modules) = mains.get(&main).map(|main| modules(main)) else {
            continue;
        };
        let targets = targets(&manifest.table);
        let found = manifest
            .table
            .get("package")
            .and_then(|package| package.get("autotests"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let problem = if found {
            "so Cargo builds this file as another one"
        } else {
            "and nothing builds this file"
        };
        for path in paths {
            let Some(file) = path.strip_prefix(&tests) else {
                continue;
            };
            let Some(name) = file.strip_suffix(".rs") else {
                continue;
            };
            if file.contains('/')
                || name == "main"
                || modules.contains(file)
                || targets.contains(&format!("tests/{file}"))
            {
                continue;
            }
            findings.push(Finding::error(
                path,
                1,
                format!(
                    "This crate builds its integration tests as one executable, {problem}. Declare it in {main} with `mod {name};`, or give it a [[test]] entry in {} when it needs its own executable.",
                    manifest.path
                ),
            ));
        }
    }
    findings
}

/// The files beside the source file `main` that it declares as modules: `name.rs` for a
/// `mod name;` outside any block, or the file that a `#[path = "..."]` attribute on it names.
/// Comments don't declare anything, and a `mod` inside an inline module names a file in a folder.
fn modules(main: &str) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let mut depth = 0_usize;
    let mut statement = String::new();
    for character in without_comments(main).chars() {
        match character {
            '{' => {
                depth += 1;
                statement.clear();
            }
            '}' => {
                depth = depth.saturating_sub(1);
                statement.clear();
            }
            ';' => {
                if depth == 0
                    && let Some(file) = module_file(&statement)
                {
                    files.insert(file);
                }
                statement.clear();
            }
            _ => statement.push(character),
        }
    }
    files
}

/// The file that the statement `statement`, without its `;`, declares as a module, if it is a
/// `mod` declaration.
fn module_file(statement: &str) -> Option<String> {
    let mut rest = statement.trim();
    let mut path = None;
    while let Some(attribute) = rest.strip_prefix("#[") {
        let (inside, after) = attribute.split_once(']')?;
        if let Some(value) = inside.trim().strip_prefix("path") {
            path = Some(
                value
                    .trim()
                    .strip_prefix('=')?
                    .trim()
                    .trim_matches('"')
                    .to_owned(),
            );
        }
        rest = after.trim_start();
    }
    if let Some(visible) = rest.strip_prefix("pub") {
        let visible = visible.trim_start();
        rest = match visible.strip_prefix('(') {
            Some(scope) => scope.split_once(')')?.1.trim_start(),
            None => visible,
        };
    }
    let name = rest.strip_prefix("mod")?;
    if !name.starts_with(char::is_whitespace) {
        return None;
    }
    let name = name.trim();
    let named = !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_alphanumeric() || character == '_');
    named.then(|| path.unwrap_or_else(|| format!("{name}.rs")))
}

/// Returns `source` without its line comments and block comments.
fn without_comments(source: &str) -> String {
    let mut text = String::with_capacity(source.len());
    let mut rest = source;
    let mut blocks = 0_usize;
    while !rest.is_empty() {
        if blocks > 0 {
            if let Some(after) = rest.strip_prefix("*/") {
                blocks -= 1;
                rest = after;
            } else if let Some(after) = rest.strip_prefix("/*") {
                blocks += 1;
                rest = after;
            } else {
                rest = &rest[rest.chars().next().map_or(1, char::len_utf8)..];
            }
        } else if let Some(after) = rest.strip_prefix("/*") {
            blocks = 1;
            rest = after;
        } else if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |end| &rest[end..]);
        } else {
            let length = rest.chars().next().map_or(1, char::len_utf8);
            text.push_str(&rest[..length]);
            rest = &rest[length..];
        }
    }
    text
}

/// The paths of the `[[test]]` targets in `manifest`, relative to its folder. A target without a
/// `path` is at `tests/<name>.rs`.
fn targets(manifest: &Table) -> BTreeSet<String> {
    manifest
        .get("test")
        .and_then(Value::as_array)
        .map(|targets| {
            targets
                .iter()
                .filter_map(|target| {
                    target
                        .get("path")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .or_else(|| {
                            target
                                .get("name")
                                .and_then(Value::as_str)
                                .map(|name| format!("tests/{name}.rs"))
                        })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKSPACE: &str = r#"
[workspace]
members = ["crates/*", "factory/runner", "xtask"]
exclude = ["crates/outside"]

[workspace.dependencies]
serde = { version = "1.0.230", features = ["derive"] }
"#;

    fn root() -> Table {
        WORKSPACE.parse().unwrap()
    }

    fn manifest(path: &str, text: &str) -> Manifest {
        Manifest {
            path: path.to_owned(),
            text: text.to_owned(),
            table: text.parse().unwrap(),
        }
    }

    fn places(findings: &[Finding]) -> Vec<(&str, usize)> {
        findings
            .iter()
            .map(|finding| (finding.path.as_str(), finding.line))
            .collect()
    }

    #[test]
    fn members_are_the_listed_folders_and_one_level_under_a_glob_without_the_excluded() {
        let members = Members::read(&root());

        assert!(members.contains("crates/a/Cargo.toml"));
        assert!(members.contains("factory/runner/Cargo.toml"));
        assert!(members.contains("xtask/Cargo.toml"));
        assert!(!members.contains("Cargo.toml"));
        assert!(!members.contains("crates/outside/Cargo.toml"));
        assert!(!members.contains("crates/a/fixtures/b/Cargo.toml"));
        assert!(!members.contains("factory/runner/model/Cargo.toml"));
        assert!(!members.contains("tests/deny-fixtures/advisory/Cargo.toml"));
        assert!(!members.contains("crates/a/src/lib.rs"));
    }

    #[test]
    fn a_manifest_that_isnt_toml_is_a_finding() {
        let finding = parse("crates/a/Cargo.toml", "[dependencies\n").unwrap_err();

        assert_eq!(
            (finding.path.as_str(), finding.line),
            ("crates/a/Cargo.toml", 1)
        );
        assert!(
            finding
                .message
                .starts_with("The layout rules can't read this manifest: "),
            "{}",
            finding.message
        );
    }

    #[test]
    fn a_member_that_pins_a_shared_crate_is_told_to_inherit_it() {
        let findings = dependencies(
            &root(),
            &[manifest(
                "crates/a/Cargo.toml",
                "[package]\nname = \"a\"\n\n[features]\nserde = []\n\n[dependencies]\nserde = \"1.0.228\"\n",
            )],
        );

        assert_eq!(places(&findings), [("crates/a/Cargo.toml", 8)]);
        assert!(
            findings[0]
                .message
                .contains("Write `serde = { workspace = true }` here"),
            "{}",
            findings[0].message
        );
    }

    #[test]
    fn a_renamed_dependency_counts_as_the_package_it_names() {
        let findings = dependencies(
            &root(),
            &[manifest(
                "crates/a/Cargo.toml",
                "[dependencies]\nserde_core = { package = \"serde\", version = \"1\" }\n",
            )],
        );

        assert_eq!(places(&findings), [("crates/a/Cargo.toml", 2)]);
        assert!(findings[0].message.starts_with("serde has its version"));
    }

    #[test]
    fn a_crate_that_two_members_pin_moves_to_the_root_and_one_user_may_keep_it() {
        let alone = manifest(
            "crates/a/Cargo.toml",
            "[dependencies]\n\"rand\" = \"0.9\"\nlocal = { path = \"../local\" }\nserde = { workspace = true }\n\n[dev-dependencies]\nrand = \"0.9\"\n",
        );
        assert_eq!(dependencies(&root(), std::slice::from_ref(&alone)), []);

        let second = manifest(
            "xtask/Cargo.toml",
            "[target.'cfg(unix)'.dev-dependencies.rand]\nversion = \"0.9\"\n",
        );
        let third = manifest(
            "factory/runner/Cargo.toml",
            "[build-dependencies]\nrand.version = \"0.9\"\n",
        );
        let findings = dependencies(&root(), &[alone, second, third]);

        assert_eq!(
            places(&findings),
            [
                ("crates/a/Cargo.toml", 2),
                ("factory/runner/Cargo.toml", 2),
                ("xtask/Cargo.toml", 1)
            ]
        );
        assert!(
            findings[0]
                .message
                .starts_with("3 manifests pin a version of rand."),
            "{}",
            findings[0].message
        );
    }

    #[test]
    fn modules_are_the_declarations_outside_blocks_and_comments() {
        let main = r#"//! One executable.
mod support;
mod one; // a comment
pub(crate) mod two;
#[cfg(unix)] mod three;
#[cfg(unix)]
pub mod bind;
#[path = "five.rs"] mod renamed;
/* mod four; */
// mod stray;
mod unix {
    mod six;
}
modular!();
"#;

        assert_eq!(
            modules(main).into_iter().collect::<Vec<_>>(),
            [
                "bind.rs",
                "five.rs",
                "one.rs",
                "support.rs",
                "three.rs",
                "two.rs"
            ]
        );
    }

    #[test]
    fn a_test_file_beside_main_needs_to_be_a_module_or_a_declared_target() {
        let manifests = [
            manifest(
                "crates/a/Cargo.toml",
                "[package]\nautotests = false\n\n[[test]]\nname = \"main\"\npath = \"tests/main.rs\"\n\n[[test]]\nname = \"engine\"\nrequired-features = [\"engine\"]\n\n[[test]]\nname = \"odd\"\npath = \"tests/elsewhere.rs\"\n",
            ),
            manifest("crates/b/Cargo.toml", "[package]\nname = \"b\"\n"),
            manifest("crates/c/Cargo.toml", "[package]\nname = \"c\"\n"),
        ];
        let mains = BTreeMap::from([
            (
                "crates/a/tests/main.rs".to_owned(),
                "mod support;\nmod start;\n// mod stray;\n".to_owned(),
            ),
            (
                "crates/c/tests/main.rs".to_owned(),
                "mod start;\n".to_owned(),
            ),
        ]);
        let paths: Vec<String> = [
            "crates/a/tests/main.rs",
            "crates/a/tests/start.rs",
            "crates/a/tests/support/instance.rs",
            "crates/a/tests/engine.rs",
            "crates/a/tests/elsewhere.rs",
            "crates/a/tests/stray.rs",
            "crates/a/tests/data.json",
            "crates/b/tests/one.rs",
            "crates/b/tests/two.rs",
            "crates/c/tests/main.rs",
            "crates/c/tests/start.rs",
            "crates/c/tests/extra.rs",
        ]
        .map(str::to_owned)
        .to_vec();

        let findings = tests(&manifests, &mains, &paths);

        assert_eq!(
            places(&findings),
            [
                ("crates/a/tests/stray.rs", 1),
                ("crates/c/tests/extra.rs", 1)
            ]
        );
        assert!(
            findings[0].message.contains(
                "and nothing builds this file. Declare it in crates/a/tests/main.rs with `mod stray;`"
            ),
            "{}",
            findings[0].message
        );
        assert!(
            findings[1]
                .message
                .contains("so Cargo builds this file as another one."),
            "{}",
            findings[1].message
        );
    }
}
