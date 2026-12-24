//! From contract [`FROM`], a service build serves its operations without startup credentials:
//! the Rust lines its commit adds outside tests read no process environment and hold no
//! credential constant. A credential a released client needs is created and read through an
//! API after the product starts, as the real service creates it. A key an official emulator's
//! publisher documents, such as Azurite's, may be a constant that cites that documentation.
//! The Azure DevOps token `azure-double-local` and managed identity's `--managed-identity-header`
//! are temporary exceptions to the rule.

use crate::late::{commit_id, git, text_at};
use crate::{Defect, defect, scope::text};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// From this contract, the build-the-fake check reads the lines the build's commit adds.
pub(crate) const FROM: u8 = 38;

/// The paths that read the process environment or the command line, at run time or when the
/// crate compiles, whether a line calls, imports, or passes them: the `std::env` functions
/// `clippy.toml` disallows for configuration, which an `#[expect(clippy::disallowed_methods)]`
/// lets a build call anyway, a grouped `std::env` import, and `option_env!`. `env::var` also
/// matches `var_os`, `vars`, and `vars_os`. The `env!` macro reads only what Cargo sets, such as
/// `CARGO_PKG_VERSION`, so it doesn't count.
const ENVIRONMENT_READS: [&str; 4] = ["env::var", "env::args", "env::{", "option_env!"];

/// The words that end a constant's name, alone or after `_` and with or without a plural `S`,
/// when it holds a secret.
const SECRET_NAMES: [&str; 3] = ["KEY", "SECRET", "PASSWORD"];

/// The connection string fields that hold a key, such as the `AccountKey` of a storage
/// account's connection string.
const KEY_FIELDS: [&str; 2] = ["AccountKey=", "SharedAccessKey="];

/// The keys official emulators accept that their publishers document, each with the page that
/// documents it. A constant may hold one when a comment above it cites that page.
const PUBLISHED_KEYS: [(&str, &str); 2] = [
    (
        "Eby8vdM02xNOcqFlqUwJPLlmEtlCDXJ1OUzFT50uSRZ6IFsuFq2UVErCz4I6tq/K1SZFPTOtr/KBHBeksoGMGw==",
        "https://learn.microsoft.com/azure/storage/common/storage-connect-azurite",
    ),
    (
        "C2y6yDjf5/R+ob0N8A7Cgv30VRDJIWEHLM+4QDU5DE2nQ9nDuVTqobD4b8mGGyPMbIZnqyMsEcaGQy67XIw/Jw==",
        "https://learn.microsoft.com/azure/cosmos-db/emulator",
    ),
];

/// The shortest literal that counts as key material: a 128-bit key encodes to 24 base64
/// characters.
const SHORTEST_KEY: usize = 24;

/// A defect for each Rust line the build's commit adds outside tests that reads the process
/// environment or command line (`environment-read`), and for each constant or static it adds
/// that holds key material (`credential-constant`): a name that ends as a key's, secret's, or
/// password's with a base64 literal, or a connection string with a key field. A key in
/// [`PUBLISHED_KEYS`] passes when the comments directly above the constant cite its page, and
/// is reported as `credential-uncited` when they don't. Each defect names the file and line
/// and, for an uncited key, the public page to cite, never the line's text, so no key material
/// reaches a log or a repair task. A file in a
/// `tests` folder, named `tests.rs`, or marked `#![cfg(test)]`, and an inline item a
/// `#[cfg(test)]` marks, belong to tests.
pub(crate) fn sourced(build: &Value, root: &Path) -> Vec<Defect> {
    let base = text(build, "base");
    let commit = text(build, "commit");
    // The schema reports a missing or malformed commit ID; Git is never given one.
    if !commit_id(base) || !commit_id(commit) {
        return Vec::new();
    }
    let diff = match git(
        root,
        &[
            "-c",
            "core.quotepath=off",
            "diff",
            "--unified=0",
            "--no-renames",
            "--no-color",
            "--no-ext-diff",
            &format!("{base}...{commit}"),
            "--",
            "*.rs",
        ],
    ) {
        Ok(diff) => diff,
        Err(error) => return vec![defect("diff-failed", format!("{base}...{commit}: {error}"))],
    };
    let mut defects = Vec::new();
    let mut tested = BTreeMap::new();
    // A declaration that rustfmt wraps, such as a constant whose long literal moves to the next
    // line, is judged once a line that ends in `;` is added, at the line it starts on.
    let mut declaration: Option<(String, usize, usize, String)> = None;
    for (path, number, line) in added(&String::from_utf8_lossy(&diff)) {
        if test_path(&path) {
            continue;
        }
        // A file the check can't read is reported once, and none of its lines are judged.
        let read = tested.entry(path.clone()).or_insert_with(|| {
            test_lines(root, commit, &path).map_or_else(
                |error| {
                    defects.push(defect("diff-failed", error));
                    None
                },
                Some,
            )
        });
        let Some((tests, lines)) = read else {
            continue;
        };
        if tests.contains(&number) {
            continue;
        }
        let code = line.trim();
        if code.starts_with("//") {
            continue;
        }
        if ENVIRONMENT_READS.iter().any(|read| code.contains(read)) {
            defects.push(defect("environment-read", format!("{path}:{number}")));
        }
        declaration = match declaration.take() {
            Some((file, start, last, text)) if file == path && last + 1 == number => {
                Some((file, start, number, format!("{text} {code}")))
            }
            _ if declares(code) => Some((path.clone(), number, number, code.to_owned())),
            _ => None,
        };
        if let Some((file, start, _, text)) = &declaration
            && code.ends_with(';')
        {
            let keys = secret_keys(text);
            let published: Vec<Option<&str>> = keys
                .iter()
                .map(|key| {
                    PUBLISHED_KEYS
                        .iter()
                        .find(|(published, _)| published == key)
                        .map(|(_, source)| *source)
                })
                .collect();
            if published.iter().any(Option::is_none) {
                defects.push(defect("credential-constant", format!("{file}:{start}")));
            } else if let Some(source) = published
                .into_iter()
                .flatten()
                .find(|source| !cited(lines, *start, source))
            {
                defects.push(defect(
                    "credential-uncited",
                    format!("{file}:{start}: cite {source} in a comment above it"),
                ));
            }
            declaration = None;
        }
    }
    defects
}

/// Whether `code` starts a constant or static item, after any visibility.
fn declares(code: &str) -> bool {
    let code = code
        .strip_prefix("pub")
        .map_or(code, |rest| match rest.strip_prefix('(') {
            Some(scoped) => scoped.split_once(')').map_or(rest, |(_, after)| after),
            None => rest,
        })
        .trim_start();
    (code.starts_with("const ") && !code.starts_with("const fn ")) || code.starts_with("static ")
}

/// Each line a unified diff with no context adds, with its file and its line number there.
fn added(diff: &str) -> Vec<(String, usize, String)> {
    let mut lines = Vec::new();
    let mut path = None;
    let mut number = 0;
    for line in diff.lines() {
        if let Some(target) = line.strip_prefix("+++ ") {
            path = target.strip_prefix("b/").map(str::to_owned);
        } else if let Some(hunk) = line.strip_prefix("@@ ") {
            number = hunk
                .split_whitespace()
                .find_map(|range| range.strip_prefix('+'))
                .and_then(|range| range.split(',').next())
                .and_then(|start| start.parse().ok())
                .unwrap_or(0);
        } else if let (Some(code), Some(path)) = (line.strip_prefix('+'), &path) {
            lines.push((path.clone(), number, code.to_owned()));
            number += 1;
        }
    }
    lines
}

/// The Microsoft Learn host, whose page paths may start with a locale such as `en-us`.
const LEARN: &str = "learn.microsoft.com/";

/// Whether the comments directly above line `start` of `lines`, past any attributes, including
/// those rustfmt wraps over several lines, cite `source`.
fn cited(lines: &[String], start: usize, source: &str) -> bool {
    let mut index = start.saturating_sub(1).min(lines.len());
    let mut attribute = false;
    while index > 0 {
        index -= 1;
        let line = lines[index].trim();
        if attribute {
            attribute = !line.starts_with("#[");
        } else if line.starts_with("//") {
            if cites(line, source) {
                return true;
            }
        } else if line.ends_with(']') {
            attribute = !line.starts_with("#[");
        } else {
            return false;
        }
    }
    false
}

/// Whether the comment `line` names the page `source`, with or without a locale after the
/// Microsoft Learn host, and with nothing after it but a fragment, a query, or punctuation.
fn cites(line: &str, source: &str) -> bool {
    let line = match line.split_once(LEARN) {
        Some((before, after)) => {
            let after = match after.split_once('/') {
                Some((segment, rest)) if locale(segment) => rest,
                _ => after,
            };
            format!("{before}{LEARN}{after}")
        }
        None => line.to_owned(),
    };
    line.match_indices(source).any(|(at, _)| {
        line[at + source.len()..].chars().next().is_none_or(|next| {
            next.is_whitespace() || matches!(next, '#' | '?' | ')' | '>' | '.' | ',')
        })
    })
}

/// Whether a path segment is a locale, such as `en-us` or `zh-hans`.
fn locale(segment: &str) -> bool {
    segment.split_once('-').is_some_and(|(language, region)| {
        language.len() == 2
            && (2..=4).contains(&region.len())
            && segment
                .bytes()
                .all(|byte| byte == b'-' || byte.is_ascii_lowercase())
    })
}

/// Whether the file at `path` holds only tests.
fn test_path(path: &str) -> bool {
    path.split('/').any(|part| part == "tests") || path.ends_with("/tests.rs")
}

/// The file's lines at `commit`, with the numbers of those that belong to tests: every line of a file whose
/// inner `#![cfg(test)]` makes it a test module, and otherwise each inline item a `#[cfg(test)]`
/// attribute marks, from the attribute to the item's `;`, or to the brace that closes its body.
/// Braces inside strings and comments aren't told apart, which a formatted test module doesn't
/// need. The file that a `#[cfg(test)] mod name;` declaration loads is judged as its own file.
fn test_lines(
    root: &Path,
    commit: &str,
    path: &str,
) -> Result<(BTreeSet<usize>, Vec<String>), String> {
    let text = text_at(root, commit, path)?.unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let owned = lines.iter().map(|line| (*line).to_owned()).collect();
    if lines
        .iter()
        .any(|line| line.trim_start().starts_with("#![cfg(test)]"))
    {
        return Ok(((1..=lines.len()).collect(), owned));
    }
    let mut tests = BTreeSet::new();
    let mut index = 0;
    while index < lines.len() {
        if !lines[index].trim_start().starts_with("#[cfg(test)]") {
            index += 1;
            continue;
        }
        let mut depth = 0_usize;
        let mut opened = false;
        let mut end = index;
        while end < lines.len() {
            let line = lines[end];
            for byte in line.bytes() {
                match byte {
                    b'{' => {
                        depth += 1;
                        opened = true;
                    }
                    b'}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            let trimmed = line.trim();
            let attribute = trimmed.starts_with("#[") && trimmed.ends_with(']');
            if !attribute && ((opened && depth == 0) || (!opened && line.contains(';'))) {
                break;
            }
            end += 1;
        }
        tests.extend(index + 1..=end.min(lines.len() - 1) + 1);
        index = end + 1;
    }
    Ok((tests, owned))
}

/// The key material the constant or static `declaration` holds: each of its string literals
/// that is base64 key material when its name ends as a secret's does, such as `ACCOUNT_KEY`,
/// and the base64 key material in each key field of the connection string its literals make,
/// joined as `concat!` joins them. A header name such as `"api-key"` or a path isn't base64, so
/// it doesn't count.
fn secret_keys(declaration: &str) -> Vec<String> {
    let Some((head, value)) = declaration.split_once(':') else {
        return Vec::new();
    };
    let name = head.split_whitespace().last().unwrap_or_default();
    let name = name.strip_suffix('S').unwrap_or(name);
    let named = SECRET_NAMES
        .iter()
        .any(|word| name == *word || name.ends_with(&format!("_{word}")));
    // The text between each pair of quotes; escapes don't occur in key material.
    let literals: Vec<&str> = value.split('"').skip(1).step_by(2).collect();
    let mut keys: Vec<String> = literals
        .iter()
        .filter(|literal| named && key_material(literal))
        .map(|literal| (*literal).to_owned())
        .collect();
    for field in literals.concat().split(';') {
        keys.extend(
            KEY_FIELDS
                .iter()
                .filter_map(|key| field.strip_prefix(key))
                .filter(|key| key_material(key))
                .map(str::to_owned),
        );
    }
    keys
}

/// Whether `text` is base64 of at least a 128-bit key.
fn key_material(text: &str) -> bool {
    text.len() >= SHORTEST_KEY
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
}
