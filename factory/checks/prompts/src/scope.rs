//! Rules for the scope and discovery outputs that compare them with each other and the design.
use crate::{Defect, defect};
use serde_json::Value;
use std::path::{Component, Path};

/// The array at `key`, or nothing.
pub(crate) fn items<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// The text at `key`, or an empty string.
pub(crate) fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

/// Choices that need the service's own behavior discovered before scenarios are written.
const DISCOVERED: [&str; 3] = ["emulate", "local-runtime", "review-surface"];

/// The scope's official route agrees with the experiences it records.
pub(crate) fn select(scope: &Value) -> Vec<Defect> {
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
    let operations = &discovery["contract"]["operations"];
    for operation in items(scope, "operations") {
        let name = text(operation, "name");
        if !operations
            .as_array()
            .is_some_and(|all| all.iter().any(|found| text(found, "operation_id") == name))
        {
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
