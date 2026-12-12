//! Rules for the scope and discovery outputs that compare them with each other and the design.
use crate::{Defect, defect};
use serde_json::Value;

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

/// Whether `source` names a location someone can open: a URL or a repository path.
fn located(source: &Value) -> bool {
    source
        .as_str()
        .is_some_and(|source| source.contains("https://") || source.contains('/'))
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
        } else if !items(condition, "sources").iter().any(located) {
            defects.push(defect(
                "ambient-unsourced",
                format!("{anchor}: no source names a URL or path"),
            ));
        }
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
