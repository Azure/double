//! The package registry rule: committed npm, Cargo, `NuGet`, and Python files
//! fetch only from the public registry of their ecosystem.
//!
//! Another registry, such as a private feed or a mirror, can ask for
//! authentication or serve other contents, so a build or a documented command
//! that restores from it fails for a reader without access. A reader whose
//! environment requires another registry sets it when they run a command.

use std::collections::BTreeMap;

use serde_json::value::RawValue;
use toml::de::DeTable;

use super::Finding;

/// The URL of the public npm registry, without its scheme.
const NPM: &str = "//registry.npmjs.org";

/// The source that `Cargo.lock` records for a crate from crates.io.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// The only package source a `nuget.config` may name.
const NUGET: &str = "https://api.nuget.org/v3/index.json";

/// Where Python packages and their index come from.
const PYPI: [&str; 2] = ["https://pypi.org/", "https://files.pythonhosted.org/"];

/// The fixtures of the `deny` command's tests, which name other sources so the
/// tests can check that it refuses them.
const DENY_FIXTURES: &str = "tests/deny-fixtures/";

/// A file whose sources the rule reads.
#[derive(Clone, Copy)]
enum Kind {
    NpmLock,
    Npmrc,
    CargoLock,
    CargoConfig,
    NugetConfig,
    /// A requirements or constraints file, or pip's configuration.
    Python,
}

fn kind(path: &str) -> Option<Kind> {
    if path.starts_with(DENY_FIXTURES) {
        return None;
    }
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    match name {
        "package-lock.json" | "npm-shrinkwrap.json" => Some(Kind::NpmLock),
        ".npmrc" => Some(Kind::Npmrc),
        "Cargo.lock" => Some(Kind::CargoLock),
        "pip.conf" | "pip.ini" => Some(Kind::Python),
        _ if name.eq_ignore_ascii_case("nuget.config") => Some(Kind::NugetConfig),
        _ if (name.starts_with("requirements") || name.starts_with("constraints"))
            && std::path::Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "txt") =>
        {
            Some(Kind::Python)
        }
        "config" | "config.toml" if folder == ".cargo" || folder.ends_with("/.cargo") => {
            Some(Kind::CargoConfig)
        }
        _ => None,
    }
}

/// Whether the rule reads the file at `path`.
pub(super) fn applies(path: &str) -> bool {
    kind(path).is_some()
}

/// Checks a file that [`applies`] selects.
pub(super) fn check(path: &str, text: &str) -> Vec<Finding> {
    let Some(kind) = kind(path) else {
        return Vec::new();
    };
    let message = match kind {
        Kind::NpmLock | Kind::Npmrc => {
            "The line names a source other than the public npm registry, https://registry.npmjs.org/. Use it."
        }
        Kind::CargoLock | Kind::CargoConfig => {
            "The line names a crate source other than crates.io. Use crates.io."
        }
        Kind::NugetConfig => {
            "The line names a source other than nuget.org, https://api.nuget.org/v3/index.json. Use it."
        }
        Kind::Python => "The line names a source other than PyPI, https://pypi.org/simple. Use it.",
    };
    // Some Windows tools start a file with a byte order mark, which the JSON
    // and XML parsers refuse.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = match kind {
        Kind::NpmLock => npm_lock(text),
        Kind::CargoLock => cargo_lock(text),
        Kind::CargoConfig => cargo_config(text),
        Kind::NugetConfig => nuget_config(text),
        Kind::Npmrc => Ok(lines_where(text, |line| !npmrc_allows(line))),
        Kind::Python => Ok(lines_where(text, |line| !python_allows(line))),
    };
    match lines {
        Ok(mut lines) => {
            lines.sort_unstable();
            lines
                .into_iter()
                .map(|line| Finding::error(path, line, message))
                .collect()
        }
        Err(line) => vec![Finding::error(
            path,
            line,
            "The file doesn't parse, so its package sources can't be checked. Fix its syntax.",
        )],
    }
}

/// The number of each line that `matches` accepts once its surrounding space is removed.
fn lines_where(text: &str, matches: impl Fn(&str) -> bool) -> Vec<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| matches(line.trim()))
        .map(|(index, _)| index + 1)
        .collect()
}

/// The number of the line that holds the byte at `offset`.
fn line_at(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

/// The members of `value`, when it's a JSON object.
fn object(value: &RawValue) -> Option<BTreeMap<String, &RawValue>> {
    serde_json::from_str(value.get()).ok()
}

/// The values of the members of `value`, when it's a JSON object.
fn members(value: Option<&RawValue>) -> Vec<&RawValue> {
    value
        .and_then(object)
        .unwrap_or_default()
        .into_values()
        .collect()
}

/// The lines of the other sources that an npm lockfile's package records resolve to.
fn npm_lock(text: &str) -> Result<Vec<usize>, usize> {
    let root: &RawValue = serde_json::from_str(text).map_err(|error| error.line())?;
    let root = object(root).unwrap_or_default();
    // Lockfile version 1 nests records under `dependencies`, version 3 lists
    // them under `packages`, and version 2 has both.
    let mut records: Vec<&RawValue> = members(root.get("packages").copied());
    let mut nested: Vec<&RawValue> = members(root.get("dependencies").copied());
    while let Some(record) = nested.pop() {
        let fields = object(record).unwrap_or_default();
        nested.extend(members(fields.get("dependencies").copied()));
        records.push(record);
    }
    Ok(records
        .into_iter()
        .filter_map(|record| object(record)?.get("resolved").copied())
        .filter(|resolved| {
            // A workspace's link is a path, without a scheme.
            serde_json::from_str::<String>(resolved.get())
                .is_ok_and(|url| url.contains("://") && !npm_url(&url))
        })
        .map(|resolved| line_at(text, resolved.get().as_ptr().addr() - text.as_ptr().addr()))
        .collect())
}

/// Parses `text` as TOML, or gives the line of its first error.
fn toml_table(text: &str) -> Result<DeTable<'_>, usize> {
    DeTable::parse(text)
        .map(toml::Spanned::into_inner)
        .map_err(|error| error.span().map_or(1, |span| line_at(text, span.start)))
}

/// The lines of the packages in a `Cargo.lock` that come from another source.
fn cargo_lock(text: &str) -> Result<Vec<usize>, usize> {
    let lock = toml_table(text)?;
    let packages = lock
        .get("package")
        .and_then(|list| list.get_ref().as_array());
    Ok(packages
        .into_iter()
        .flat_map(|list| list.iter())
        .filter_map(|package| package.get_ref().as_table()?.get("source"))
        .filter(|source| source.get_ref().as_str() != Some(CRATES_IO))
        .map(|source| line_at(text, source.span().start))
        .collect())
}

/// The lines of a Cargo configuration that add a registry or replace where
/// crates come from. Settings that leave crates.io in place pass.
fn cargo_config(text: &str) -> Result<Vec<usize>, usize> {
    let config = toml_table(text)?;
    let mut lines = Vec::new();
    for section in ["source", "registries"] {
        let Some((key, value)) = config.iter().find(|(key, _)| key.get_ref() == section) else {
            continue;
        };
        let Some(entries) = value.get_ref().as_table() else {
            lines.push(line_at(text, key.span().start));
            continue;
        };
        for (name, entry) in entries {
            if name.get_ref() != "crates-io" {
                lines.push(line_at(text, name.span().start));
                continue;
            }
            let settings = entry.get_ref().as_table();
            for (setting, _) in settings.into_iter().flatten() {
                // Each key of `source.crates-io` replaces crates.io. Under
                // `registries`, only `index` says where crates come from.
                if section == "source" || setting.get_ref() == "index" {
                    lines.push(line_at(text, setting.span().start));
                }
            }
        }
    }
    Ok(lines)
}

/// The lines of the other sources under `packageSources` in a `nuget.config`.
fn nuget_config(text: &str) -> Result<Vec<usize>, usize> {
    let document = roxmltree::Document::parse(text).map_err(|error| error.pos().row as usize)?;
    Ok(document
        .root_element()
        .children()
        .filter(|section| section.has_tag_name("packageSources"))
        .flat_map(|section| section.children())
        .filter(|entry| entry.has_tag_name("add"))
        .filter_map(|entry| entry.attribute_node("value"))
        // A folder of packages is a path, without a scheme.
        .filter(|source| source.value().contains("://") && source.value() != NUGET)
        .map(|source| line_at(text, source.range().start))
        .collect())
}

/// Whether a line of an `.npmrc` names no other registry.
fn npmrc_allows(line: &str) -> bool {
    if line.starts_with(['#', ';']) {
        return true;
    }
    // A line that starts with `//` configures the registry it names.
    if line.starts_with("//") {
        return line
            .strip_prefix(NPM)
            .is_some_and(|rest| rest.starts_with('/'));
    }
    match line.split_once('=') {
        Some((key, value)) => {
            let key = key.trim();
            let registry = key == "registry" || key.ends_with(":registry");
            !registry || npm_url(value.trim().trim_matches(['"', '\'']))
        }
        None => true,
    }
}

/// Whether a line of a requirements file or of pip's configuration names no
/// other source.
fn python_allows(line: &str) -> bool {
    if line.starts_with(['#', ';']) {
        return true;
    }
    // A comment starts at a `#` that follows a space or a tab.
    let end = line
        .match_indices('#')
        .find(|(at, _)| line[..*at].ends_with(char::is_whitespace))
        .map_or(line.len(), |(at, _)| at);
    urls(&line[..end]).all(|url| PYPI.iter().any(|start| url.starts_with(start)))
}

/// Each URL in `line`, from its scheme to the next space.
fn urls(line: &str) -> impl Iterator<Item = &str> {
    line.split_whitespace().filter_map(|word| {
        // `-i` and `-f` take their URL with no space between.
        let word = word
            .strip_prefix("-i")
            .or_else(|| word.strip_prefix("-f"))
            .unwrap_or(word);
        let scheme = word[..word.find("://")?]
            .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "+.-".contains(c));
        Some(&word[scheme.len()..])
    })
}

/// Whether `url` is the public npm registry or a URL under it.
fn npm_url(url: &str) -> bool {
    url.strip_prefix("https:")
        .and_then(|rest| rest.strip_prefix(NPM))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
