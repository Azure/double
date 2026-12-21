//! The locations discovery read, in the form scenarios and `unsupported` entries cite them.
//!
//! Discovery names most locations in full. A released client, the specification, and a recording
//! are named once by repository and commit, with the files read relative to them; a citation of
//! `<repository>/blob/<commit>/<path>` names one of those files too.
use crate::scope::{items, text};
use serde_json::Value;
use std::collections::BTreeSet;

/// A location reduced to the file it names: percent-decoded, lower case, without a fragment, line
/// suffix, or trailing slash, and for a file in a repository, `<repository>/blob/<revision>/<path>`,
/// without a query, so `?plain=1` names the same file.
pub(crate) fn normalize(location: &str) -> String {
    let mut location = location.trim();
    if let Some(at) = location.find('#') {
        location = &location[..at];
    }
    if let Some(at) = location.find('?')
        && parse(location).is_some_and(|(_, segments)| repository_file(&segments))
    {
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

/// Whether URL path `segments` name a file in a repository, `<owner>/<name>/blob/<revision>/<path>`
/// after any leading path of the repository's own URL.
fn repository_file(segments: &[String]) -> bool {
    segments.iter().enumerate().any(|(at, segment)| {
        segment == "blob"
            && at >= 2
            && segments[..at].iter().all(|part| !part.is_empty())
            && segments.len() > at + 2
            && !segments[at + 1].is_empty()
            && file_path(&segments[at + 2..])
    })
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

/// An `https://` URL split into its lower-case host and its percent-decoded, lower-case path
/// segments, without the query or fragment.
pub(crate) fn page(url: &str) -> Option<(String, Vec<String>)> {
    parse(url)
}

/// An `https://` URL split into its lower-case host and its percent-decoded, lower-case path
/// segments, without the query or fragment.
fn parse(url: &str) -> Option<(String, Vec<String>)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if host.is_empty() {
        return None;
    }
    let segments = path
        .split('/')
        .map(|segment| decode(segment).to_lowercase())
        .collect();
    Some((host.to_ascii_lowercase(), segments))
}

/// Whether `url` is an `https://` URL that names a host, by the syntax the workflow schemas' `https_url`
/// asks for: two or more dot-separated labels of letters, digits, and hyphens, an optional port,
/// and no whitespace.
pub(crate) fn web(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.chars().any(char::is_whitespace) {
        return false;
    }
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let (name, port) = authority.split_once(':').unwrap_or((authority, "1"));
    let label = |label: &str| {
        !label.is_empty()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    name.split('.').count() > 1
        && name.split('.').all(label)
        && (1..=5).contains(&port.len())
        && port.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether `segments` name a file: at least one segment, none empty, `.`, or `..`.
pub(crate) fn file_path<S: AsRef<str>>(segments: &[S]) -> bool {
    !segments.is_empty()
        && segments.iter().all(|segment| {
            let segment = segment.as_ref();
            !segment.is_empty() && segment != "." && segment != ".." && !segment.contains('\\')
        })
}

/// Whether `file` is a path relative to a repository's root that names a file: no scheme, drive,
/// query, fragment, or whitespace, and no empty, `.`, or `..` segment. Discovery's call citations and
/// the locations scenarios trace to share this rule, so `send` names a file at the root.
pub(crate) fn relative_file(file: &str) -> bool {
    !file.contains(['?', '#', ':'])
        && !file.chars().any(char::is_whitespace)
        && file_path(&file.split('/').collect::<Vec<_>>())
}

/// The revision and file `source` names in `repo` as `<repository>/blob/<revision>/<path>`,
/// compared by URL part, so a query or fragment never stands in for the file path.
pub(crate) fn blob(source: &str, repo: &str) -> Option<(String, Vec<String>)> {
    if repo.trim().is_empty() {
        return None;
    }
    let (host, segments) = parse(source)?;
    let (repo_host, mut base) = parse(&repository(repo))?;
    while base.last().is_some_and(String::is_empty) {
        base.pop();
    }
    if host != repo_host || base.is_empty() {
        return None;
    }
    let rest = segments.strip_prefix(base.as_slice())?;
    let [blob, revision, file @ ..] = rest else {
        return None;
    };
    (blob == "blob" && file_path(file)).then(|| (revision.clone(), file.to_vec()))
}

/// Whether `source` names a file in `repo` at `commit`: `<repository>/blob/<commit>/<path>`,
/// with the commit in the revision position and a file path after it.
pub(crate) fn at_commit(source: &str, repo: &str, commit: &str) -> bool {
    let commit = commit.trim().to_lowercase();
    !commit.is_empty() && blob(source, repo).is_some_and(|(revision, _)| revision == commit)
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
/// A call shape's `source` names its file by the same rule as the discovery check, so a file at the
/// client's root without an extension counts too.
pub(crate) fn read(discovery: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    written(discovery, &mut found);
    for client in items(discovery, "clients") {
        let (repo, commit) = (text(client, "repository"), text(client, "commit"));
        if !repo.trim().is_empty() && !commit.trim().is_empty() {
            for call in items(client, "call_shapes") {
                let file = text(call, "source").split('#').next().unwrap_or_default();
                if relative_file(file) {
                    let base = repository(repo);
                    found.insert(normalize(&format!("{base}/blob/{}/{file}", commit.trim())));
                }
            }
        }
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
