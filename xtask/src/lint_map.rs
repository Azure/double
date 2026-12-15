//! Compares the guideline-to-lint map in the contribution-review Rust reference with
//! `[workspace.lints]` and with the review checklist in the same reference.
//!
//! The map lists every configured lint, and nothing else. A link in the map's Source
//! column doesn't also appear in the checklist's Source column, which holds only the
//! conventions that no lint decides. The check reads no other checklist column.

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use crate::{workspace_lints, workspace_root};

/// The reference that holds the map and the checklist, relative to the workspace root.
const REFERENCE: &str = ".github/skills/contribution-review/references/rust-conventions.md";

const MAP_HEADING: &str = "## Lints that decide a convention";
const CHECKLIST_HEADING: &str = "## Review what the tools do not decide";

/// A disagreement between the map, `[workspace.lints]`, and the checklist.
#[derive(Debug, PartialEq, Eq)]
enum Finding {
    NotInMap(String),
    NotConfigured(String),
    InChecklist(String),
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInMap(lint) => write!(
                f,
                "{lint}: [workspace.lints] configures this lint, but the guideline-to-lint map doesn't list it"
            ),
            Self::NotConfigured(lint) => write!(
                f,
                "{lint}: the guideline-to-lint map lists this lint, but [workspace.lints] doesn't configure it"
            ),
            Self::InChecklist(source) => write!(
                f,
                "{source}: the guideline-to-lint map's Source column and the review checklist's Source column both cite this source"
            ),
        }
    }
}

/// A Markdown table: its header cells and the cells of each body row.
#[derive(Debug)]
struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// Reads the first table after the line `heading` and before the next heading.
    fn after(markdown: &str, heading: &str) -> Result<Self, String> {
        let mut lines = markdown
            .lines()
            .skip_while(|line| line.trim_end() != heading)
            .skip(1)
            .take_while(|line| !line.starts_with('#'))
            .skip_while(|line| !line.starts_with('|'))
            .take_while(|line| line.starts_with('|'))
            .map(cells);
        let header = lines
            .next()
            .ok_or_else(|| format!("the reference has no table under \"{heading}\""))?;
        Ok(Self {
            header,
            rows: lines.skip(1).collect(),
        })
    }

    fn column(&self, name: &str) -> Result<impl Iterator<Item = &str>, String> {
        let index = self
            .header
            .iter()
            .position(|cell| cell == name)
            .ok_or_else(|| format!("a table in the reference has no \"{name}\" column"))?;
        Ok(self
            .rows
            .iter()
            .filter_map(move |row| row.get(index).map(String::as_str)))
    }
}

fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    line.split('|').map(|cell| cell.trim().to_owned()).collect()
}

fn code_spans(cell: &str) -> impl Iterator<Item = &str> {
    cell.split('`').skip(1).step_by(2)
}

fn link_targets(cell: &str) -> impl Iterator<Item = &str> {
    cell.split("](")
        .skip(1)
        .filter_map(|rest| rest.split_once(')').map(|(target, _)| target))
}

/// Checks the map in `reference`, or in the workspace's reference when `None`,
/// and prints a summary.
///
/// # Errors
///
/// Returns an error that lists every finding, or an error when a file can't be
/// read or the reference lacks the map or the checklist.
pub fn run(reference: Option<&Path>) -> Result<(), Box<dyn Error>> {
    let root = workspace_root();
    let path = reference.map_or_else(|| root.join(REFERENCE), Path::to_path_buf);
    let markdown = fs::read_to_string(&path)
        .map_err(|error| format!("can't read {}: {error}", path.display()))?;
    let configured = workspace_lints::names(&fs::read_to_string(root.join("Cargo.toml"))?)?;
    let map = Table::after(&markdown, MAP_HEADING)?;
    let checklist = Table::after(&markdown, CHECKLIST_HEADING)?;
    let mapped: BTreeSet<&str> = map.column("Lints")?.flat_map(code_spans).collect();
    let map_sources: BTreeSet<&str> = map.column("Source")?.flat_map(link_targets).collect();
    let checklist_sources: BTreeSet<&str> =
        checklist.column("Source")?.flat_map(link_targets).collect();

    let findings = compare(&configured, &mapped, &map_sources, &checklist_sources);
    if findings.is_empty() {
        writeln!(
            io::stdout(),
            "ok: the guideline-to-lint map lists the {} lints in [workspace.lints], and no link in the review checklist's Source column also appears in the map's Source column",
            configured.len()
        )?;
        Ok(())
    } else {
        let lines: Vec<String> = findings.iter().map(ToString::to_string).collect();
        Err(lines.join("\n").into())
    }
}

fn compare(
    configured: &BTreeSet<String>,
    mapped: &BTreeSet<&str>,
    map_sources: &BTreeSet<&str>,
    checklist_sources: &BTreeSet<&str>,
) -> Vec<Finding> {
    let configured_names: BTreeSet<&str> = configured.iter().map(String::as_str).collect();
    let not_in_map = configured_names
        .difference(mapped)
        .map(|lint| Finding::NotInMap((*lint).to_owned()));
    let not_configured = mapped
        .difference(&configured_names)
        .map(|lint| Finding::NotConfigured((*lint).to_owned()));
    let in_checklist = map_sources
        .intersection(checklist_sources)
        .map(|source| Finding::InChecklist((*source).to_owned()));
    not_in_map
        .chain(not_configured)
        .chain(in_checklist)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# Rust conventions

## Lints that decide a convention

Intro text.

| Convention | Lints | Source |
|---|---|---|
| Spell names in Rust casing | `nonstandard_style`, `clippy::upper_case_acronyms` | [Casing](https://example.com/naming#c-case) |
| Log rather than print | `clippy::print_stdout` | [Logging](https://example.com/log), [Clippy](https://example.com/clippy) |

## Review what the tools do not decide

| Convention | Review question and alternative | Source |
|---|---|---|
| Names | Is the name precise? Use `Manager` sparingly. | [Precise names](https://example.com/names) |
";

    fn set<'a>(items: &[&'a str]) -> BTreeSet<&'a str> {
        items.iter().copied().collect()
    }

    #[test]
    fn map_table_yields_lints_and_sources() {
        let map = Table::after(SAMPLE, MAP_HEADING).unwrap();

        let lints: BTreeSet<&str> = map.column("Lints").unwrap().flat_map(code_spans).collect();
        let sources: BTreeSet<&str> = map
            .column("Source")
            .unwrap()
            .flat_map(link_targets)
            .collect();

        assert_eq!(
            lints,
            set(&[
                "nonstandard_style",
                "clippy::upper_case_acronyms",
                "clippy::print_stdout"
            ])
        );
        assert_eq!(
            sources,
            set(&[
                "https://example.com/naming#c-case",
                "https://example.com/log",
                "https://example.com/clippy"
            ])
        );
    }

    #[test]
    fn checklist_table_stops_at_its_section() {
        let checklist = Table::after(SAMPLE, CHECKLIST_HEADING).unwrap();

        let sources: BTreeSet<&str> = checklist
            .column("Source")
            .unwrap()
            .flat_map(link_targets)
            .collect();

        assert_eq!(sources, set(&["https://example.com/names"]));
    }

    #[test]
    fn missing_section_is_an_error() {
        let error = Table::after("# Rust conventions\n", MAP_HEADING).unwrap_err();

        assert_eq!(
            error,
            "the reference has no table under \"## Lints that decide a convention\""
        );
    }

    #[test]
    fn source_in_map_and_checklist_is_a_finding() {
        let configured = BTreeSet::from(["clippy::print_stdout".to_owned()]);

        let findings = compare(
            &configured,
            &set(&["clippy::print_stdout"]),
            &set(&["https://example.com/log"]),
            &set(&["https://example.com/log", "https://example.com/names"]),
        );

        assert_eq!(
            findings,
            [Finding::InChecklist("https://example.com/log".to_owned())]
        );
    }
}
