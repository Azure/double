//! The parts of the service registry and the operations snapshot that a service build may change:
//! its own service's `spec` pin and its own entry in the snapshot, which `cargo xtask coverage`
//! reads.

use azure_double_service_registry::{coverage::complete, services, shared};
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

/// Why a build of the service `short` may not change the registry from `before` to `after`, or
/// `None` when it may. It may change only the service's own `spec` entry. An empty `unpinned` list
/// there says that the service has no other API, so the build may keep one only with the
/// specification files that the maintainer who wrote it checked. A build that drops the list of a
/// service that `page`, the page with the coverage table before the build, shows as complete records the version
/// in `complete_as_of`, and no build changes that field otherwise. The check compares the parsed
/// services, so a change to a YAML comment or to the layout passes; a registry the shared reader
/// refuses after the build fails with its reason.
pub(crate) fn registry_change(
    short: &str,
    page: &str,
    before: &str,
    after: &str,
) -> Option<String> {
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
        (Ok(others), Ok(unchanged)) if others == unchanged => {
            let claim = complete_pin(short, after);
            let kept = claim == complete_pin(short, before);
            if claim.is_some() && !kept {
                return Some(format!(
                    "{REGISTRY}: the `spec` pin of {short} has `unpinned: []`, which only a maintainer adds, for one `commit`, `api_version`, and list of `files`; name the APIs that `files` leave out, or remove `unpinned`"
                ));
            }
            let version = field(short, after, "complete_as_of");
            if complete(page, short) && !kept {
                let last = field(short, before, "api_version");
                return last.filter(|last| version.as_ref() != Some(last)).map(|last| {
                    format!("{REGISTRY}: the `spec` pin of {short} needs `complete_as_of: \"{last}\"`, the version at which the base shows the service as complete, because the build takes away its empty `unpinned` list")
                });
            }
            let earlier = field(short, before, "complete_as_of");
            (version != earlier).then(|| {
                let fix = earlier.map_or_else(
                    || "remove the field".to_owned(),
                    |earlier| format!("restore `complete_as_of: \"{earlier}\"`"),
                );
                format!("{REGISTRY}: the build changes `complete_as_of` in the `spec` pin of {short}, which it may do only when it takes away the empty `unpinned` list of a service that the base shows as complete; {fix}")
            })
        }
        (_, Err(error)) => Some(format!("{REGISTRY} {error}")),
        _ => Some(format!(
            "{REGISTRY}: the build changes more than the `spec` pin of {short}"
        )),
    }
}

/// The `commit`, `api_version`, and `files` of the `spec` pin of the service `short` in the registry
/// text `registry` when the pin has an empty `unpinned` list, so the service's row can show ✅.
fn complete_pin(short: &str, registry: &str) -> Option<[Yaml; 3]> {
    let pin = spec_pin(short, registry)?;
    pin["unpinned"]
        .as_vec()?
        .is_empty()
        .then(|| ["commit", "api_version", "files"].map(|field| pin[field].clone()))
}

/// The `spec` pin of the service `short` in the registry text `registry`.
fn spec_pin(short: &str, registry: &str) -> Option<Yaml> {
    services(registry)
        .ok()?
        .iter()
        .find(|service| service["short"].as_str() == Some(short))
        .map(|service| service["spec"].clone())
        .filter(|spec| !spec.is_badvalue())
}

/// The fields of the `spec` pin of the service `short` in the registry text `registry` that fix
/// what its snapshot entry holds.
fn snapshot_pin(short: &str, registry: &str) -> Option<[Yaml; 6]> {
    let pin = spec_pin(short, registry)?;
    Some(
        [
            "repository",
            "commit",
            "api_version",
            "files",
            "only_paths",
            "areas",
        ]
        .map(|field| pin[field].clone()),
    )
}

/// The text at `key` in the `spec` pin of the service `short` in the registry text `registry`.
fn field(short: &str, registry: &str, key: &str) -> Option<String> {
    services(registry)
        .ok()?
        .iter()
        .find(|service| service["short"].as_str() == Some(short))
        .and_then(|service| service["spec"][key].as_str())
        .map(str::to_owned)
}

/// Whether the registry entry `entry` is the one of the service `short`.
fn entry_is(entry: &yaml_rust2::yaml::Hash, short: &str) -> bool {
    entry
        .get(&Yaml::String("short".to_owned()))
        .and_then(Yaml::as_str)
        == Some(short)
}

/// Why the build may not change the snapshot from `before` to `after`, or `None` when it may. It
/// may change only the entry of the service `short`, and an entry the base holds only when the
/// `repository`, `commit`, `api_version`, `files`, `only_paths`, or `areas` of the service's `spec`
/// pin differ between the registry texts `registry_before` and `registry_after`. A missing snapshot
/// holds no entry.
pub(crate) fn snapshot_change(
    short: &str,
    registry_before: &str,
    registry_after: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Option<String> {
    // The service's own entries, and those of the other services.
    let entries = |text: Option<&str>| -> Option<(Vec<Value>, Vec<Value>)> {
        let Some(text) = text else {
            return Some((Vec::new(), Vec::new()));
        };
        let snapshot: Value = serde_json::from_str(text).ok()?;
        Some(
            snapshot["services"]
                .as_array()?
                .iter()
                .cloned()
                .partition(|service| service["short"] == short),
        )
    };
    let Some((own_after, others_after)) = entries(after) else {
        return Some(format!(
            "{SNAPSHOT} isn't a snapshot with a `services` list"
        ));
    };
    let Some((own_before, _)) = entries(before).filter(|(_, others)| *others == others_after)
    else {
        return Some(format!(
            "{SNAPSHOT}: the build changes the entries of services other than {short}"
        ));
    };
    let pin = |registry: &str| snapshot_pin(short, registry);
    let earlier = pin(registry_before);
    (!own_before.is_empty()
        && own_before != own_after
        && earlier.is_some()
        && earlier == pin(registry_after))
    .then(|| {
        format!("{SNAPSHOT}: the build changes the entry of {short} but not the `repository`, `commit`, `api_version`, `files`, `only_paths`, or `areas` of its `spec` pin; restore the entry the base has")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "services:\n  - short: graph\n    paths: [docs/services/graph/**]\n  - short: arm\n    paths: [docs/services/arm/**]\n    spec:\n      commit: a\n";

    /// The services page on which every operation of the service is implemented.
    const DONE: &str = "<!-- coverage:start -->\n| ✅ | [Resource Manager](services/arm/README.md) |\n<!-- coverage:end -->\n";
    /// The services page on which some operations of the service aren't implemented.
    const PARTIAL: &str = "<!-- coverage:start -->\n| 🟡 | [Resource Manager](services/arm/README.md) |\n<!-- coverage:end -->\n";

    const EMPTY_LIST: &str = "docs/services/services.yaml: the `spec` pin of arm has `unpinned: []`, which only a maintainer adds, for one `commit`, `api_version`, and list of `files`; name the APIs that `files` leave out, or remove `unpinned`";

    #[test]
    fn a_build_may_change_only_its_own_spec_pin() {
        let own = BEFORE.replace(
            "  - short: arm",
            "    spec:\n      commit: b\n  - short: arm",
        );
        let other = BEFORE.replace("commit: a", "commit: b");
        let paths = BEFORE.replace("[docs/services/arm/**]", "[docs/**]");

        assert_eq!(registry_change("graph", PARTIAL, BEFORE, &own), None);
        for after in [other, paths] {
            assert_eq!(
                registry_change("graph", PARTIAL, BEFORE, &after).as_deref(),
                Some(
                    "docs/services/services.yaml: the build changes more than the `spec` pin of graph"
                )
            );
        }
    }

    #[test]
    fn only_a_maintainer_adds_an_empty_unpinned_list() {
        let list = |unpinned: &str| format!("{BEFORE}      unpinned: {unpinned}\n");

        for before in [BEFORE.to_owned(), list("[Keys]")] {
            assert_eq!(
                registry_change("arm", PARTIAL, &before, &list("[]")).as_deref(),
                Some(EMPTY_LIST)
            );
        }
        for (before, after) in [("[]", "[]"), ("[]", "[Keys]"), ("[Keys]", "[Roles]")] {
            assert_eq!(
                registry_change("arm", PARTIAL, &list(before), &list(after)),
                None
            );
        }
    }

    #[test]
    fn a_build_that_changes_the_pinned_files_drops_the_empty_unpinned_list() {
        let pin = |spec: &str, unpinned: &str| {
            format!("services:\n  - short: arm\n    spec: {{{spec}{unpinned}}}\n")
        };
        let checked = "commit: a, api_version: '1', files: [one.json]";
        let before = pin(checked, ", unpinned: []");

        for changed in [
            "commit: b, api_version: '1', files: [one.json]",
            "commit: a, api_version: '2', files: [one.json]",
            "commit: a, api_version: '1', files: [one.json, two.json]",
            "commit: a, api_version: '1'",
        ] {
            assert_eq!(
                registry_change("arm", PARTIAL, &before, &pin(changed, ", unpinned: []"))
                    .as_deref(),
                Some(EMPTY_LIST),
                "{changed}"
            );
            for unpinned in ["", ", unpinned: [Keys]"] {
                assert_eq!(
                    registry_change("arm", PARTIAL, &before, &pin(changed, unpinned)),
                    None,
                    "{changed}{unpinned}"
                );
            }
        }
        let routes = pin(checked, ", optional_version: [Get], unpinned: []");
        assert_eq!(registry_change("arm", PARTIAL, &before, &routes), None);
    }

    #[test]
    fn a_build_that_ends_a_complete_service_records_its_version() {
        let pin = |version: &str, rest: &str| {
            format!(
                "services:\n  - short: arm\n    spec: {{commit: a, api_version: '{version}', files: [one.json]{rest}}}\n"
            )
        };
        let needs = |version: &str| {
            Some(format!(
                "docs/services/services.yaml: the `spec` pin of arm needs `complete_as_of: \"{version}\"`, the version at which the base shows the service as complete, because the build takes away its empty `unpinned` list"
            ))
        };
        let other = |fix: &str| {
            Some(format!(
                "docs/services/services.yaml: the build changes `complete_as_of` in the `spec` pin of arm, which it may do only when it takes away the empty `unpinned` list of a service that the base shows as complete; {fix}"
            ))
        };
        let extra = other("remove the field");
        let restore = other("restore `complete_as_of: \"1\"`");
        let was_complete = pin("2", ", unpinned: []");
        let earlier = pin("2", ", complete_as_of: '1'");
        let again = pin("2", ", unpinned: [], complete_as_of: '1'");

        for (page, before, version, rest, expected) in [
            // The service was complete, and the build changes its pin.
            (DONE, &was_complete, "3", ", complete_as_of: '2'", None),
            (DONE, &was_complete, "3", "", needs("2")),
            (
                DONE,
                &was_complete,
                "3",
                ", complete_as_of: '3'",
                needs("2"),
            ),
            (DONE, &was_complete, "2", ", unpinned: [Keys]", needs("2")),
            (DONE, &again, "3", ", complete_as_of: '1'", needs("2")),
            // It stays complete.
            (DONE, &was_complete, "2", ", unpinned: []", None),
            (DONE, &again, "2", ", unpinned: []", restore.clone()),
            (
                DONE,
                &was_complete,
                "2",
                ", unpinned: [], complete_as_of: '2'",
                extra.clone(),
            ),
            // Every API was pinned, but not every operation was implemented.
            (PARTIAL, &was_complete, "3", "", None),
            (
                PARTIAL,
                &was_complete,
                "3",
                ", complete_as_of: '2'",
                extra.clone(),
            ),
            // It was complete at a version before the base.
            (PARTIAL, &earlier, "3", ", complete_as_of: '1'", None),
            (PARTIAL, &earlier, "3", "", restore.clone()),
            (
                PARTIAL,
                &earlier,
                "3",
                ", complete_as_of: '2'",
                restore.clone(),
            ),
        ] {
            assert_eq!(
                registry_change("arm", page, before, &pin(version, rest)),
                expected,
                "{before} {version}{rest}"
            );
        }
    }

    #[test]
    fn a_build_may_change_only_its_own_snapshot_entry() {
        let before = r#"{"services": [{"short": "arm", "commit": "a"}]}"#;
        let own = r#"{"services": [{"short": "arm", "commit": "a"}, {"short": "graph"}]}"#;
        let other = r#"{"services": [{"short": "arm", "commit": "b"}, {"short": "graph"}]}"#;

        let change = |before, after| snapshot_change("graph", BEFORE, BEFORE, before, after);

        assert_eq!(change(Some(before), Some(own)), None);
        assert_eq!(
            change(None, Some(r#"{"services": [{"short": "graph"}]}"#)),
            None
        );
        assert_eq!(
            change(Some(before), Some(other)).as_deref(),
            Some(
                "docs/services/specs.json: the build changes the entries of services other than graph"
            )
        );
    }

    #[test]
    fn a_second_yaml_document_is_refused() {
        let after = format!("{BEFORE}---\nservices: []\n");

        assert_eq!(
            registry_change("arm", PARTIAL, BEFORE, &after).as_deref(),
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
