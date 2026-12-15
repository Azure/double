//! The locations discovery read, in the form scenarios and `unsupported` entries cite them.
//!
//! Discovery names most locations in full. A released client, the specification, and a recording
//! are named once by repository and commit, with the files read relative to them; a citation of
//! `<repository>/blob/<commit>/<path>` names one of those files too.
use crate::scope::{items, text};
use serde_json::Value;
use std::collections::BTreeSet;

/// A location reduced to the file it names: percent-decoded, lower case, without a fragment, line
/// suffix, or trailing slash.
pub(crate) fn normalize(location: &str) -> String {
    let mut location = location.trim();
    if let Some(at) = location.find('#') {
        location = &location[..at];
    }
    let mut location = decode(location).to_lowercase();
    if let Some((head, tail)) = location.rsplit_once(':')
        && !tail.is_empty()
        && tail.chars().all(|c| c.is_ascii_digit() || c == '-')
        && tail.starts_with(|c: char| c.is_ascii_digit())
    {
        location = head.to_owned();
    }
    location.trim_end_matches('/').to_owned()
}

/// `text` with each `%XX` escape replaced by its byte, so `DeleteRg%5B2022-09-01%5D.json` and
/// `DeleteRg[2022-09-01].json` name one file; an escape that isn't two hex digits stays as written.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escape = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escape {
            decoded.push(byte);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Every location written out in `value`, normalized.
fn written(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            for token in text.split_whitespace() {
                let token = token.trim_matches(|c: char| {
                    !(c.is_alphanumeric() || matches!(c, '/' | '_' | '-' | '#' | '.' | ':' | '~'))
                });
                let token = token.trim_end_matches(['.', ':']);
                if token.len() >= 8 && (token.contains("http") || token.contains('/')) {
                    found.insert(normalize(token));
                }
            }
        }
        Value::Array(entries) => entries.iter().for_each(|entry| written(entry, found)),
        Value::Object(fields) => fields.values().for_each(|entry| written(entry, found)),
        _ => {}
    }
}

/// A repository as a URL: `owner/name` is on GitHub; a trailing slash or `.git` is dropped.
pub(crate) fn repository(name: &str) -> String {
    let name = name.trim().trim_end_matches('/');
    let name = name.strip_suffix(".git").unwrap_or(name);
    if name.contains("://") {
        name.to_owned()
    } else {
        format!("https://github.com/{}", name.trim_start_matches('/'))
    }
}

/// The repository-relative paths a text names: in each `;`-separated part, the first word, up to
/// any `:` that starts a note. Full URLs and `none` entries name no relative path.
fn relative(text: &str) -> Vec<&str> {
    text.split(';')
        .filter_map(|part| part.split_whitespace().next())
        .filter(|word| !word.contains("://") && !word.to_lowercase().starts_with("none"))
        .map(|word| {
            let word = match (word.find(':'), word.find('#')) {
                (Some(colon), Some(hash)) if hash < colon => word,
                (Some(colon), _) => &word[..colon],
                _ => word,
            };
            word.trim_end_matches([',', ';', '.'])
                .trim_start_matches("./")
                .trim_start_matches('/')
        })
        .filter(|word| word.contains('/') || word.contains('.'))
        .collect()
}

/// Adds `<repository>/blob/<commit>/<path>` for every relative path in `values`.
fn composed<'v>(
    repo: &str,
    commit: &str,
    values: impl IntoIterator<Item = &'v Value>,
    found: &mut BTreeSet<String>,
) {
    if repo.trim().is_empty() || commit.trim().is_empty() {
        return;
    }
    let base = repository(repo);
    let mut texts = Vec::new();
    for value in values {
        collect(value, &mut texts);
    }
    for path in texts.iter().flat_map(|text| relative(text)) {
        found.insert(normalize(&format!("{base}/blob/{}/{path}", commit.trim())));
    }
}

/// Every string in `value`.
fn collect<'v>(value: &'v Value, texts: &mut Vec<&'v str>) {
    match value {
        Value::String(text) => texts.push(text),
        Value::Array(entries) => entries.iter().for_each(|entry| collect(entry, texts)),
        Value::Object(fields) => fields.values().for_each(|entry| collect(entry, texts)),
        _ => {}
    }
}

/// Every location discovery read, normalized: each one it writes out, and each file it names
/// relative to a released client's, the specification's, or a recording's repository and commit.
pub(crate) fn read(discovery: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    written(discovery, &mut found);
    for client in items(discovery, "clients") {
        let read = [
            "reachable",
            "call_shapes",
            "lockfile",
            "settings",
            "unresolved",
        ];
        composed(
            text(client, "repository"),
            text(client, "commit"),
            read.iter().map(|key| &client[*key]),
            &mut found,
        );
    }
    let specification = &discovery["contract"]["specification"];
    composed(
        text(specification, "repository"),
        text(specification, "commit"),
        [&specification["files"]],
        &mut found,
    );
    for recording in items(&discovery["observations"], "recordings") {
        composed(
            text(recording, "repository"),
            text(recording, "commit"),
            [&recording["path"]],
            &mut found,
        );
    }
    found
}
