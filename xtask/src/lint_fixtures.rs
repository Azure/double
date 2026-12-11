//! Runs Clippy on `tests/lint-fixtures` with the workspace lint configuration and
//! checks that each fixture file produces exactly the lints it expects.
//!
//! A fixture file names each lint it expects on its own `// expect-lint:` line.
//! The crate root, `src/lib.rs`, only declares the fixture modules.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use crate::workspace_lints;

const EXPECT_MARKER: &str = "// expect-lint:";

/// Lint names grouped by the fixture file they belong to, relative to the
/// fixture crate.
type Lints = BTreeMap<PathBuf, BTreeSet<String>>;

/// A difference between the lints a fixture expects and the lints Clippy reports.
#[derive(Debug, PartialEq, Eq)]
enum Finding {
    NoExpectedLint(PathBuf),
    NotReported { file: PathBuf, lint: String },
    NotExpected { file: PathBuf, lint: String },
}

impl Finding {
    fn file(&self) -> &Path {
        match self {
            Self::NoExpectedLint(file)
            | Self::NotReported { file, .. }
            | Self::NotExpected { file, .. } => file,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoExpectedLint(file) => {
                write!(f, "{}: the fixture expects no lint", file.display())
            }
            Self::NotReported { file, lint } => {
                write!(f, "{}: Clippy didn't report {lint}", file.display())
            }
            Self::NotExpected { file, lint } => write!(
                f,
                "{}: Clippy reported {lint}, which the fixture doesn't expect",
                file.display()
            ),
        }
    }
}

/// Checks every lint fixture and prints one line per fixture.
///
/// # Errors
///
/// Returns an error when Clippy can't run or any fixture differs from its
/// expected lints.
pub fn run() -> Result<(), Box<dyn Error>> {
    let root = workspace_root();
    let fixtures = root.join("tests").join("lint-fixtures");
    let expected = expected_lints(&fixtures)?;
    let reported = clippy_lints(root, &fixtures)?;
    let findings = compare(&expected, &reported);
    print_report(&expected, &findings)?;
    if findings.is_empty() {
        Ok(())
    } else {
        Err(format!("{} lint fixture findings", findings.len()).into())
    }
}

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the xtask crate sits in the workspace root")
}

fn cargo() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

fn expected_lints(fixtures: &Path) -> Result<Lints, Box<dyn Error>> {
    let crate_root = Path::new("src").join("lib.rs");
    let mut lints = Lints::new();
    for file in rust_files(&fixtures.join("src"))? {
        let relative = relative_to(fixtures, &file);
        if relative != crate_root {
            lints.insert(relative, expected_in(&fs::read_to_string(&file)?));
        }
    }
    Ok(lints)
}

fn expected_in(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix(EXPECT_MARKER))
        .map(|lint| lint.trim().to_owned())
        .collect()
}

fn rust_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            files.extend(rust_files(&path)?);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(files)
}

fn clippy_lints(root: &Path, fixtures: &Path) -> Result<Lints, Box<dyn Error>> {
    let flags = workspace_lints::compiler_flags(&fs::read_to_string(root.join("Cargo.toml"))?)?;
    let output = Command::new(cargo())
        .args(["clippy", "--quiet", "--locked", "--message-format=json"])
        .arg("--manifest-path")
        .arg(fixtures.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(target_dir(root)?.join("lint-fixtures"))
        .arg("--")
        .args(flags)
        .env("CLIPPY_CONF_DIR", root)
        .output()?;
    let stdout = succeeded(output, "cargo clippy")?;
    Ok(reported_lints(&stdout, fixtures))
}

fn target_dir(root: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let output = Command::new(cargo())
        .args(["metadata", "--format-version=1", "--no-deps", "--locked"])
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .output()?;
    let metadata: Value = serde_json::from_str(&succeeded(output, "cargo metadata")?)?;
    let target = metadata["target_directory"]
        .as_str()
        .ok_or("cargo metadata reported no target directory")?;
    Ok(PathBuf::from(target))
}

fn succeeded(output: Output, command: &str) -> Result<String, Box<dyn Error>> {
    if output.status.success() {
        Ok(String::from_utf8(output.stdout)?)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("{command} failed with {}:\n{stderr}", output.status).into())
    }
}

/// Groups the lint names in Cargo's JSON messages by the file of each
/// diagnostic's primary span.
fn reported_lints(messages: &str, fixtures: &Path) -> Lints {
    let mut lints = Lints::new();
    for message in messages
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-message")
    {
        let diagnostic = &message["message"];
        if let Some(lint) = diagnostic["code"]["code"].as_str() {
            let file = primary_file(diagnostic).unwrap_or("<no source file>");
            lints
                .entry(relative_to(fixtures, Path::new(file)))
                .or_default()
                .insert(lint.to_owned());
        }
    }
    lints
}

fn primary_file(diagnostic: &Value) -> Option<&str> {
    diagnostic["spans"]
        .as_array()?
        .iter()
        .find(|span| span["is_primary"] == true)?["file_name"]
        .as_str()
}

fn relative_to(base: &Path, file: &Path) -> PathBuf {
    file.strip_prefix(base).unwrap_or(file).to_path_buf()
}

fn compare(expected: &Lints, reported: &Lints) -> Vec<Finding> {
    let none = BTreeSet::new();
    let mut findings = Vec::new();
    for (file, lints) in expected {
        if lints.is_empty() {
            findings.push(Finding::NoExpectedLint(file.clone()));
        }
        let found = reported.get(file).unwrap_or(&none);
        findings.extend(lints.difference(found).map(|lint| Finding::NotReported {
            file: file.clone(),
            lint: lint.clone(),
        }));
    }
    for (file, lints) in reported {
        let wanted = expected.get(file).unwrap_or(&none);
        findings.extend(lints.difference(wanted).map(|lint| Finding::NotExpected {
            file: file.clone(),
            lint: lint.clone(),
        }));
    }
    findings
}

fn print_report(expected: &Lints, findings: &[Finding]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    for (file, lints) in expected {
        let status = if findings.iter().any(|finding| finding.file() == file) {
            "FAILED"
        } else {
            "ok"
        };
        let lints: Vec<&str> = lints.iter().map(String::as_str).collect();
        if lints.is_empty() {
            writeln!(out, "{status} {}", file.display())?;
        } else {
            writeln!(out, "{status} {}: {}", file.display(), lints.join(", "))?;
        }
    }
    for finding in findings {
        writeln!(out, "  {finding}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lints(entries: &[(&str, &[&str])]) -> Lints {
        entries
            .iter()
            .map(|(file, names)| {
                let names = names.iter().map(|name| (*name).to_owned()).collect();
                (PathBuf::from(file), names)
            })
            .collect()
    }

    #[test]
    fn fixture_without_expected_lint_fails() {
        let expected = lints(&[("src/empty.rs", &[])]);

        assert_eq!(
            compare(&expected, &Lints::new()),
            [Finding::NoExpectedLint(PathBuf::from("src/empty.rs"))]
        );
    }

    #[test]
    fn expected_lint_that_clippy_does_not_report_fails() {
        let expected = lints(&[("src/mutex.rs", &["clippy::disallowed_types"])]);

        assert_eq!(
            compare(&expected, &Lints::new()),
            [Finding::NotReported {
                file: PathBuf::from("src/mutex.rs"),
                lint: "clippy::disallowed_types".to_owned(),
            }]
        );
    }

    #[test]
    fn lint_that_no_fixture_expects_fails() {
        let expected = lints(&[("src/mutex.rs", &["clippy::disallowed_types"])]);
        let reported = lints(&[
            ("src/mutex.rs", &["clippy::disallowed_types"]),
            ("src/lib.rs", &["missing_docs"]),
        ]);

        assert_eq!(
            compare(&expected, &reported),
            [Finding::NotExpected {
                file: PathBuf::from("src/lib.rs"),
                lint: "missing_docs".to_owned(),
            }]
        );
    }

    #[test]
    fn expect_lint_lines_name_the_expected_lints() {
        let source = "//! A fixture.\n// expect-lint: clippy::unwrap_used\n// expect-lint: non_snake_case\nfn f() {}\n";

        assert_eq!(
            expected_in(source),
            BTreeSet::from([
                "clippy::unwrap_used".to_owned(),
                "non_snake_case".to_owned()
            ])
        );
    }

    #[test]
    fn reported_lints_are_grouped_by_primary_span_file() {
        let messages = [
            r#"{"reason":"compiler-artifact"}"#,
            r#"{"reason":"compiler-message","message":{"code":{"code":"clippy::disallowed_types"},"spans":[{"file_name":"src/other.rs","is_primary":false},{"file_name":"src/mutex.rs","is_primary":true}]}}"#,
            r#"{"reason":"compiler-message","message":{"code":null,"spans":[]}}"#,
        ]
        .join("\n");

        assert_eq!(
            reported_lints(&messages, Path::new("fixtures")),
            lints(&[("src/mutex.rs", &["clippy::disallowed_types"])])
        );
    }
}
