//! Rules for the scope and discovery outputs that compare them with each other and the design.
use crate::{Defect, defect, external, registry::Registry};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Component, Path};

/// The array at `key`, or nothing.
pub(crate) fn items<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// The text at `key`, or an empty string.
pub(crate) fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

/// Each question the build routed back to `step` has an entry in `evidence_answers` with the
/// question as the build wrote it: an answer, or a gap that says no source settles it, with the
/// sources read. The schema requires the answer or gap and the sources. When `located_sources`
/// holds, as it does from contract 7, each source is an `https://` URL or a file in this
/// repository, such as an acceptance suite's verified recipe for running a released client
/// offline.
pub(crate) fn answered(
    output: &Value,
    build: Option<&Value>,
    step: &str,
    located_sources: bool,
) -> Vec<Defect> {
    let Some(build) = build else {
        return Vec::new();
    };
    let answers = items(output, "evidence_answers");
    let unanswered = items(&build["needs_evidence"], step)
        .iter()
        .map(|question| text(question, "question"))
        .filter(|question| {
            !answers
                .iter()
                .any(|answer| text(answer, "question") == *question)
        })
        .map(|question| defect("question-unanswered", question));
    let unsourced = answers
        .iter()
        .filter(|answer| located_sources && !items(answer, "sources").iter().all(located))
        .map(|answer| {
            defect(
                "answer-unsourced",
                format!(
                    "{}: each source is an https:// URL or the path of a file in this repository",
                    text(answer, "question")
                ),
            )
        });
    unanswered.chain(unsourced).collect()
}

/// A reply to a route back keeps the step's earlier result, which the scenarios and the build
/// already rest on, and adds only answers and gaps. Each other top-level field that differs from
/// `earlier` is a defect, because the run returns straight to the build, and so is an earlier
/// answer or gap the reply leaves out.
pub(crate) fn kept(output: &Value, earlier: Option<&Value>) -> Vec<Defect> {
    const ADDED: [&str; 2] = ["evidence_answers", "gaps"];
    let Some(earlier) = earlier else {
        return Vec::new();
    };
    let (Some(fields), Some(before)) = (output.as_object(), earlier.as_object()) else {
        return Vec::new();
    };
    let keys: BTreeSet<&String> = fields.keys().chain(before.keys()).collect();
    let changed = keys
        .into_iter()
        .filter(|key| !ADDED.contains(&key.as_str()))
        .filter(|key| fields.get(*key) != before.get(*key));
    let dropped = ADDED.iter().filter(|key| {
        let now = items(output, key);
        items(earlier, key).iter().any(|entry| !now.contains(entry))
    });
    changed
        .map(String::as_str)
        .chain(dropped.copied())
        .map(|key| defect("changed-on-route-back", format!("`{key}`")))
        .collect()
}

/// Choices that need the service's own behavior discovered before scenarios are written.
pub(crate) const DISCOVERED: [&str; 3] = ["emulate", "local-runtime", "review-surface"];

/// HTTP methods an operation can send.
const METHODS: [&str; 6] = ["GET", "PUT", "PATCH", "POST", "DELETE", "HEAD"];

/// A request path reduced to what the join compares: lower case, without the scheme, host,
/// query, or a trailing slash, and with every `{parameter}` written `{}`.
fn route(path: &str) -> String {
    let path = path.trim();
    let path = match path.find("://") {
        Some(at) => {
            let rest = &path[at + 3..];
            rest.find('/').map_or("/", |slash| &rest[slash..])
        }
        None => path,
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut reduced = String::new();
    let mut inside = false;
    for c in path.to_lowercase().chars() {
        match c {
            '{' => {
                inside = true;
                reduced.push_str("{}");
            }
            '}' => inside = false,
            _ if !inside => reduced.push(c),
            _ => {}
        }
    }
    let trimmed = reduced.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The method and route an operation names: its own `method` and `path`, or, for a scope
/// written before operations had them, the first method word in its name and the path after it.
fn request(operation: &Value) -> Option<(String, String)> {
    let method = text(operation, "method");
    let path = text(operation, "path");
    if !method.is_empty() && !path.is_empty() {
        return Some((method.to_uppercase(), route(path)));
    }
    let name = text(operation, "name");
    let words: Vec<&str> = name.split_whitespace().collect();
    let at = words
        .iter()
        .position(|word| METHODS.contains(&word.trim_end_matches(':')))?;
    let path = words[at + 1..]
        .iter()
        .find(|word| word.starts_with('/') || word.contains("://"))?;
    let path = path.split([';', ',']).next().unwrap_or_default();
    Some((words[at].trim_end_matches(':').to_owned(), route(path)))
}

/// The entry in `found` that a scope operation refers to: one whose `key` field equals the
/// operation's name, or that sends the same method to the same route.
pub(crate) fn matching<'v>(operation: &Value, found: &'v [Value], key: &str) -> Option<&'v Value> {
    let name = text(operation, "name");
    let wanted = request(operation);
    found.iter().find(|entry| {
        text(entry, key) == name
            || wanted.as_ref().is_some_and(|(method, path)| {
                text(entry, "method").eq_ignore_ascii_case(method)
                    && route(text(entry, "path")) == *path
            })
    })
}

/// The scope's official route agrees with the experiences it records, and each operation another
/// service provides gives a registered service as its provider.
pub(crate) fn select(scope: &Value, registry: &Registry) -> Vec<Defect> {
    let official = scope["official_implementation"].as_bool().unwrap_or(false);
    let chosen: Vec<&str> = items(scope, "experiences")
        .iter()
        .filter(|entry| text(entry, "choice") == "official")
        .map(|entry| text(entry, "experience"))
        .collect();
    let mut defects = Vec::new();
    for experience in items(scope, "experiences") {
        experience_sourced(experience, std::slice::from_ref(experience), &mut defects);
    }
    if !official {
        defects.extend(chosen.iter().map(|experience| {
            defect(
                "official-unrouted",
                format!(
                    "`{experience}` is served by an official emulator or local runtime, so \
                     official_implementation must be true"
                ),
            )
        }));
    } else if chosen.is_empty() {
        defects.push(defect(
            "official-unrecorded",
            "official_implementation is true but no experience records the choice `official`",
        ));
    }
    for operation in items(scope, "operations") {
        let provider = text(operation, "provided_by").trim();
        if !provider.is_empty() {
            defects.extend(external::unregistered(
                text(operation, "name"),
                provider,
                registry,
            ));
        }
    }
    defects
}

/// Whether `source` starts with a location someone can open: an `https://` URL with a host, or
/// a path to a file in the repository, relative to its root, with an optional `#` fragment.
fn located(source: &Value) -> bool {
    let Some(location) = source.as_str().and_then(|s| s.split_whitespace().next()) else {
        return false;
    };
    if let Some(rest) = location.strip_prefix("https://") {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return host.contains('.') && !host.starts_with('.') && !host.ends_with('.');
    }
    let file = location.split('#').next().unwrap_or_default();
    let path = Path::new(file);
    !file.is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        && path.is_file()
}

/// Each `sources` entry of `entry` locates its source, and there is at least one.
fn sourced(entry: &Value) -> bool {
    let sources = items(entry, "sources");
    !sources.is_empty() && sources.iter().all(located)
}

/// A defect for `experience` unless each of `entries` has sources that all name a location.
fn experience_sourced(experience: &Value, entries: &[Value], defects: &mut Vec<Defect>) {
    if !entries.iter().all(sourced) {
        defects.push(defect(
            "experience-unsourced",
            format!(
                "{}: each source is an https:// URL or a repository path",
                text(experience, "experience")
            ),
        ));
    }
}

/// The discovery covers the scope and every ambient condition the design lists.
pub(crate) fn discover(
    discovery: &Value,
    scope: Option<&Value>,
    conditions: &[String],
    registry: &Registry,
) -> Vec<Defect> {
    let mut defects = Vec::new();
    for anchor in conditions {
        let condition = &discovery["ambient"][anchor.as_str()];
        if condition.is_null() {
            defects.push(defect(
                "ambient-missing",
                format!(
                    "{anchor}: record its effect, or \"no effect found\" with the sources searched"
                ),
            ));
        } else if !sourced(condition) {
            defects.push(defect(
                "ambient-unsourced",
                format!("{anchor}: each source is an https:// URL or a repository path"),
            ));
        }
    }
    for experience in items(discovery, "experiences") {
        experience_sourced(experience, items(experience, "findings"), &mut defects);
    }
    defects.extend(external::check(discovery, registry));
    let Some(scope) = scope else {
        return defects;
    };
    let analyzed: Vec<&Value> = items(discovery, "clients")
        .iter()
        .map(|client| &client["client"])
        .collect();
    for client in items(scope, "clients") {
        let same = |seen: &&Value| {
            text(seen, "package") == text(client, "package")
                && text(seen, "version") == text(client, "version")
        };
        if !analyzed.iter().any(same) {
            defects.push(defect(
                "client-unanalyzed",
                format!("{} {}", text(client, "package"), text(client, "version")),
            ));
        }
    }
    let operations = items(&discovery["contract"], "operations");
    for operation in items(scope, "operations") {
        let name = text(operation, "name");
        let provider = text(operation, "provided_by").trim();
        if let Some(entry) = external::entry(operation, discovery) {
            defects.extend(external::mismatch(operation, entry, registry));
            defects.extend(external::untraced(operation, discovery));
            continue;
        }
        if !provider.is_empty() {
            defects.push(defect(
                "operation-undiscovered",
                format!(
                    "{name}: provided by {provider}; record it under external_operations when a \
                     released client sends it, or under dependencies when this service does"
                ),
            ));
        } else if matching(operation, operations, "operation_id").is_none() {
            defects.push(defect("operation-undiscovered", name));
        }
    }
    for experience in items(scope, "experiences") {
        if !DISCOVERED.contains(&text(experience, "choice")) {
            continue;
        }
        let wanted = text(experience, "experience");
        let found = items(discovery, "experiences").iter().any(|entry| {
            text(entry, "experience") == wanted && !items(entry, "findings").is_empty()
        });
        if !found {
            defects.push(defect("experience-undiscovered", wanted));
        }
    }
    defects
}
