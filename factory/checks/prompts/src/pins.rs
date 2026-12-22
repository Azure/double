//! The parts of the service registry and the operations snapshot that a service build may change:
//! its own service's `spec` pin and its own entry in the snapshot, which `cargo xtask coverage`
//! reads.

use azure_double_service_registry::{services, shared};
use serde_json::Value;
use yaml_rust2::Yaml;

/// The service registry, relative to the repository.
pub(crate) const REGISTRY: &str = "docs/services/services.yaml";
/// The operations snapshot, relative to the repository.
pub(crate) const SNAPSHOT: &str = "docs/services/specs.json";

/// Whether the registry text `registry` gives the service `short` a `spec` pin. A registry the
/// shared reader refuses pins nothing.
pub(crate) fn pinned(short: &str, registry: &str) -> bool {
    services(registry).is_ok_and(|services| {
        services
            .iter()
            .find(|service| service["short"].as_str() == Some(short))
            .is_some_and(|service| !service["spec"].is_badvalue())
    })
}

/// Why the registry change from `before` to `after` isn't limited to the `spec` entry of the
/// service `short`, or `None` when it is. The check compares the parsed services, so a change to
/// a YAML comment or to the layout passes; a registry the shared reader refuses after the build
/// fails with its reason.
pub(crate) fn registry_change(short: &str, before: &str, after: &str) -> Option<String> {
    let outside = |text: &str| -> Result<Vec<Yaml>, String> {
        let mut services: Vec<Yaml> = services(text)?
            .into_iter()
            .map(|service| match service {
                Yaml::Hash(mut entry) if entry_is(&entry, short) => {
                    entry.remove(&Yaml::String("spec".to_owned()));
                    Yaml::Hash(entry)
                }
                other => other,
            })
            .collect();
        // The shared files are every build's, so no build may change them.
        services.push(Yaml::Array(
            shared(text)?.into_iter().map(Yaml::String).collect(),
        ));
        Ok(services)
    };
    match (outside(before), outside(after)) {
        (Ok(before), Ok(after)) if before == after => None,
        (_, Err(error)) => Some(format!("{REGISTRY} {error}")),
        _ => Some(format!(
            "{REGISTRY}: the build changes more than the `spec` pin of {short}"
        )),
    }
}

/// Whether the registry entry `entry` is the one of the service `short`.
fn entry_is(entry: &yaml_rust2::yaml::Hash, short: &str) -> bool {
    entry
        .get(&Yaml::String("short".to_owned()))
        .and_then(Yaml::as_str)
        == Some(short)
}

/// Why the snapshot change from `before` to `after` isn't limited to the entry of the service
/// `short`, or `None` when it is. A missing snapshot holds no entry.
pub(crate) fn snapshot_change(
    short: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Option<String> {
    let others = |text: Option<&str>| -> Option<Vec<Value>> {
        let Some(text) = text else {
            return Some(Vec::new());
        };
        let snapshot: Value = serde_json::from_str(text).ok()?;
        Some(
            snapshot["services"]
                .as_array()?
                .iter()
                .filter(|service| service["short"] != short)
                .cloned()
                .collect(),
        )
    };
    match (others(before), others(after)) {
        (Some(before), Some(after)) if before == after => None,
        (_, None) => Some(format!(
            "{SNAPSHOT} isn't a snapshot with a `services` list"
        )),
        _ => Some(format!(
            "{SNAPSHOT}: the build changes the entries of services other than {short}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "services:\n  - short: graph\n    paths: [docs/services/graph/**]\n  - short: arm\n    paths: [docs/services/arm/**]\n    spec:\n      commit: a\n";

    #[test]
    fn a_build_may_change_only_its_own_spec_pin() {
        let own = BEFORE.replace(
            "  - short: arm",
            "    spec:\n      commit: b\n  - short: arm",
        );
        let other = BEFORE.replace("commit: a", "commit: b");
        let paths = BEFORE.replace("[docs/services/arm/**]", "[docs/**]");

        assert_eq!(registry_change("graph", BEFORE, &own), None);
        for after in [other, paths] {
            assert_eq!(
                registry_change("graph", BEFORE, &after).as_deref(),
                Some(
                    "docs/services/services.yaml: the build changes more than the `spec` pin of graph"
                )
            );
        }
    }

    #[test]
    fn a_build_may_change_only_its_own_snapshot_entry() {
        let before = r#"{"services": [{"short": "arm", "commit": "a"}]}"#;
        let own = r#"{"services": [{"short": "arm", "commit": "a"}, {"short": "graph"}]}"#;
        let other = r#"{"services": [{"short": "arm", "commit": "b"}, {"short": "graph"}]}"#;

        assert_eq!(snapshot_change("graph", Some(before), Some(own)), None);
        assert_eq!(
            snapshot_change("graph", None, Some(r#"{"services": [{"short": "graph"}]}"#)),
            None
        );
        assert_eq!(
            snapshot_change("graph", Some(before), Some(other)).as_deref(),
            Some(
                "docs/services/specs.json: the build changes the entries of services other than graph"
            )
        );
    }

    #[test]
    fn a_second_yaml_document_is_refused() {
        let after = format!("{BEFORE}---\nservices: []\n");

        assert_eq!(
            registry_change("arm", BEFORE, &after).as_deref(),
            Some("docs/services/services.yaml holds more than one YAML document")
        );
    }

    #[test]
    fn only_a_service_with_a_spec_entry_is_pinned() {
        assert!(pinned("arm", BEFORE));
        assert!(!pinned("graph", BEFORE));
        assert!(!pinned("missing", BEFORE));
    }
}
