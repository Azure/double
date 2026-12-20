//! `cargo xtask coverage --check`, which checks a pinned service's routes, covering tests, and
//! the operations table on its page against its pinned REST specification.

use crate::{Defect, defect};
use std::{
    path::Path,
    process::{Command, Stdio},
};

/// The comment that starts the operations table.
const START: &str = "<!-- operations:start -->";

/// A defect for each finding of the check when the build-the-fake step builds a service with a
/// `spec` pin: a route whose method or path differs from its operation, an operation without a
/// covering test, a stale table, and the rest. The build fixes them before the docs step runs.
pub(crate) fn build(root: &Path) -> Vec<Defect> {
    match findings(root) {
        Ok(found) => found
            .into_iter()
            .map(|line| defect("operations-check", line))
            .collect(),
        Err(error) => vec![defect("operations-check", error)],
    }
}

/// A defect for each finding about a service page when `page` holds an operations table: a stale
/// table, a missing page or markers, or a table without a pin. The build-the-fake check already
/// reports the findings about routes and tests. When the task fails and no line names a file, such
/// as when it can't read the registry or doesn't build, its output is the defect, since the task
/// stopped before it checked any page.
pub(crate) fn page(root: &Path, page: &str) -> Vec<Defect> {
    if !page.contains(START) {
        return Vec::new();
    }
    match findings(root) {
        Ok(found) if !found.is_empty() && !found.iter().any(|line| names_a_file(line)) => {
            vec![defect("operations-check", found.join("\n"))]
        }
        Ok(found) => found
            .into_iter()
            .filter(|line| about_a_page(line))
            .map(|line| defect("operations-check", line))
            .collect(),
        Err(error) => vec![defect("operations-check", error)],
    }
}

/// Whether an output line is a finding about a file, which it names first as a repository path.
fn names_a_file(line: &str) -> bool {
    line.split_whitespace()
        .next()
        .is_some_and(|file| file.contains('/'))
}

/// Whether a finding is about a service page, which it names first.
fn about_a_page(finding: &str) -> bool {
    finding
        .split_whitespace()
        .next()
        .is_some_and(|file| file.starts_with("docs/services/") && file.ends_with("/README.md"))
}

/// The findings that `cargo xtask coverage --check` prints in the repository at `root`, one per
/// line, or why it couldn't run.
fn findings(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("cargo")
        .args(["--quiet", "--locked", "xtask", "coverage", "--check"])
        .current_dir(root)
        // Cargo's own log would otherwise come before the task's findings.
        .env_remove("CARGO_LOG")
        // The task builds in the repository's own target folder, not in one the caller set.
        .env_remove("CARGO_TARGET_DIR")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run `cargo xtask coverage --check`: {error}"))?;
    if output.status.success() {
        return Ok(Vec::new());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let text = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    if text.is_empty() {
        return Err(format!(
            "`cargo xtask coverage --check` failed with {} and printed nothing",
            output.status
        ));
    }
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}
