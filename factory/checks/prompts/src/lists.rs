//! The parts of the repository's lists that a build may change with the crate, the suite, or the
//! service it adds. A test in `xtask` compares each list with the files it lists, so a build that
//! adds one without its entry fails that test.
use crate::late::{git, text_at};
use azure_double_markdown::between;
use serde_json::Value;
use std::path::Path;

/// The page whose crate table has a row for each crate that `cargo xtask pages` finds, and the
/// comments around that table.
const CRATES: &str = "docs/architecture.md";
const TABLE: (&str, &str) = ("<!-- crates:start -->", "<!-- crates:end -->");

/// The portal's service catalog, which `portal/extensions/catalog/generate.mjs` builds from the
/// registry, the service pages, and the acceptance suites: a `services` list with an entry for
/// each registered service, and a record under `records` for each service with coverage, read from
/// `docs/providers/<short>/coverage.json` when that file holds a valid record and otherwise from
/// the service page's coverage matrix.
const CATALOG: &str = "portal/extensions/modules/catalog/data/all.json";

/// A list of the acceptance suites: its file, the lines that lead to its first entry, in order,
/// and how to read the entry that starts the lines given, as its suite and its number of lines.
struct Suites {
    path: &'static str,
    opening: &'static [&'static str],
    entry: for<'a> fn(&[&'a str]) -> Option<(&'a str, usize)>,
}

/// The task that runs a suite, and the workflow that runs each of them.
const SUITES: [Suites; 2] = [
    Suites {
        path: "xtask/src/acceptance_suite.rs",
        opening: &["const SUITES: &[Suite] = &["],
        entry: element,
    },
    Suites {
        path: ".github/workflows/ci-acceptance.yml",
        opening: &["  acceptance-suites:", "      matrix:", "        entry:"],
        entry: row,
    },
];

/// Whether a diff hunk of `path`, from `commit` to the worktree, lies between the crate table's
/// comments on both sides. `old` and `new` are its first line and line count on each side.
pub(crate) fn in_crate_table(
    root: &Path,
    commit: &str,
    path: &str,
    old: (usize, usize),
    new: (usize, usize),
) -> bool {
    let inside = |page: &str, (start, length): (usize, usize)| {
        between(page, TABLE.0, TABLE.1).is_some_and(|[before, block, _]| {
            let (first, last) = (
                before.lines().count(),
                before.lines().count() + block.matches('\n').count(),
            );
            // A side with no lines names the line its hunk follows.
            first + usize::from(length > 0) <= start && start + length.max(1) <= last
        })
    };
    path == CRATES
        && git(root, &["show", &format!("{commit}:{path}")])
            .is_ok_and(|page| inside(&String::from_utf8_lossy(&page), old))
        && std::fs::read_to_string(root.join(path)).is_ok_and(|page| inside(&page, new))
}

/// `files` without [`CRATES`] when `commit` changes only that page's crate table.
pub(crate) fn beside_crate_table(
    root: &Path,
    base: &str,
    commit: &str,
    files: Vec<String>,
) -> Result<Vec<String>, String> {
    beside(root, base, commit, files, CRATES, |page| {
        let [before, _, after] = between(page, TABLE.0, TABLE.1)?;
        Some(vec![before.to_owned(), after.to_owned()])
    })
}

/// `files` without each of [`SUITES`] where `commit` changes only the entries of suites whose
/// folder under `tests/acceptance` is `owned`. check-and-repair commits those entries, and the
/// build that repairs what it finds keeps them.
pub(crate) fn beside_suites(
    root: &Path,
    base: &str,
    commit: &str,
    files: Vec<String>,
    owned: impl Fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let owned = |suite: &str| owned(&format!("tests/acceptance/{suite}/suite.toml"));
    SUITES.iter().try_fold(files, |files, list| {
        beside(root, base, commit, files, list.path, |text| {
            without_suites(text, list, owned)
        })
    })
}

/// `files` without [`CATALOG`] when `commit` changes only the entry of the service `short` in the
/// catalog's `services` list and its record under `records`. The comparison reads the JSON, so
/// the layout of the file is left to the test that compares it with the generator's.
pub(crate) fn beside_catalog(
    root: &Path,
    base: &str,
    commit: &str,
    files: Vec<String>,
    short: &str,
) -> Result<Vec<String>, String> {
    beside(root, base, commit, files, CATALOG, |text| {
        let mut catalog: Value = serde_json::from_str(text).ok()?;
        catalog
            .get_mut("services")?
            .as_array_mut()?
            .retain(|service| service.get("id").and_then(Value::as_str) != Some(short));
        catalog.get_mut("records")?.as_object_mut()?.remove(short);
        Some(vec![catalog.to_string()])
    })
}

/// Whether `path` is a regular file that isn't executable at `commit`. Git records that as the
/// mode `100644`.
fn plain_file(root: &Path, commit: &str, path: &str) -> Result<bool, String> {
    let listing = ["ls-tree", "--full-tree", "--format=%(objectmode)"];
    let mode = git(root, &[&listing[..], &[commit, "--", path]].concat())
        .map_err(|error| format!("{path} at {commit}: cannot look up the file: {error}"))?;
    Ok(mode.trim_ascii() == b"100644")
}

/// `files` without `path` when the file is a plain one at both commits and the text that `rest`
/// leaves of it is the same at both. A commit that changes its mode keeps the path, and so does
/// one that puts anything else in its place, such as a directory, whose text is never read.
fn beside(
    root: &Path,
    base: &str,
    commit: &str,
    mut files: Vec<String>,
    path: &str,
    rest: impl Fn(&str) -> Option<Vec<String>>,
) -> Result<Vec<String>, String> {
    let listed = files.iter().any(|file| file == path);
    if listed && plain_file(root, base, path)? && plain_file(root, commit, path)? {
        let before = text_at(root, base, path)?.and_then(|text| rest(&text));
        let after = text_at(root, commit, path)?.and_then(|text| rest(&text));
        if before.is_some() && before == after {
            files.retain(|file| file != path);
        }
    }
    Ok(files)
}

/// The lines of `text` without the entries of `owned` suites in `list`, or `None` when it has no
/// such list. The list ends at the first line that starts no entry.
fn without_suites(text: &str, list: &Suites, owned: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut at = 0;
    for opening in list.opening {
        at += lines[at..].iter().position(|line| line == opening)? + 1;
    }
    let mut kept = lines[..at].to_vec();
    while let Some((suite, length)) = (list.entry)(&lines[at..]) {
        if !owned(suite) {
            kept.extend(&lines[at..at + length]);
        }
        at += length;
    }
    kept.extend(&lines[at..]);
    Some(kept.into_iter().map(str::to_owned).collect())
}

/// The workflow's entry: one `- { suite: NAME }` line.
fn row<'a>(lines: &[&'a str]) -> Option<(&'a str, usize)> {
    let suite = lines
        .first()?
        .strip_prefix("          - { suite: ")?
        .strip_suffix(" }")?;
    named(suite).then_some((suite, 1))
}

/// The task's entry: a `Suite { name: "NAME", .. }` element that rustfmt laid out.
fn element<'a>(lines: &[&'a str]) -> Option<(&'a str, usize)> {
    let end = lines.iter().position(|line| *line == "    },")?;
    let (first, fields) = lines[..end].split_first()?;
    let suite = fields
        .first()?
        .strip_prefix("        name: \"")?
        .strip_suffix("\",")?;
    (*first == "    Suite {" && named(suite) && enclosed(&fields.join("\n")))
        .then_some((suite, end + 1))
}

/// Whether `suite` is folder names under `tests/acceptance`, so it names no other folder.
fn named(suite: &str) -> bool {
    suite.split('/').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
    })
}

/// Whether `fields` stays inside the braces around it, so it can't end its element and start
/// something else. It may hold no comment, statement, escape, or character literal, because a
/// bracket or a quote in one would mislead the count.
fn enclosed(fields: &str) -> bool {
    let mut depth = 0_usize;
    let mut quoted = false;
    for character in fields.chars() {
        match character {
            '\\' | '\'' | '#' | ';' => return false,
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => match depth.checked_sub(1) {
                Some(outer) => depth = outer,
                None => return false,
            },
            '/' => return false,
            _ => {}
        }
    }
    depth == 0 && !quoted
}
