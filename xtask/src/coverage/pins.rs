//! Reads the REST specification pin of each service from the service registry.

use std::collections::BTreeMap;
use std::fmt::Write;

use yaml_rust2::Yaml;

use super::page::joined;
use super::snapshot::Operation;

/// One service's pinned REST specification, from its `spec` entry in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pin {
    /// The service's short name, which also names its folder under `docs/services/`.
    pub(crate) short: String,
    /// The service's name in the registry, such as `Azure Key Vault`.
    pub(crate) service: String,
    /// The specification's name in the findings and on the page, such as `Key Vault secrets`.
    pub(crate) name: String,
    /// The GitHub repository that holds the specification, as `owner/name`.
    pub(crate) repository: String,
    /// The full commit of `repository` that the pin reads.
    pub(crate) commit: String,
    /// The API version Azure Double emulates.
    pub(crate) api_version: String,
    /// The specification files, relative to `repository`.
    pub(crate) files: Vec<String>,
    /// The paths whose operations the pin counts, from `only_paths`, for each file that it counts
    /// only in part.
    pub(crate) only_paths: BTreeMap<String, Vec<String>>,
    /// The paths of each area whose operations the pin counts, from `areas`, or none when the pin
    /// doesn't count by area.
    pub(crate) areas: BTreeMap<String, Vec<String>>,
    /// The operations whose final version capture a route may leave out, from `optional_version`.
    pub(crate) optional_version: Vec<String>,
    /// The path a request sends before an operation's specification path, for each group of
    /// operations, from `endpoint_paths`: the group is the text of the operation ID before its first
    /// `_`, and the path is the part of the specification's host template that a request sends in
    /// its path, such as `/{account}/{queue}`. The group `*` is every group without its own path.
    pub(crate) endpoint_paths: Vec<(String, String)>,
    /// The service's APIs that the pin leaves out, from `unpinned`, or `None` when it doesn't say.
    pub(crate) unpinned: Option<Vec<String>>,
    /// The last API version at which all of the service was implemented, from `complete_as_of`.
    pub(crate) complete_as_of: Option<String>,
    /// The path patterns of the service's own code: its registry `paths` and its provider crate.
    pub(crate) owns: Vec<String>,
}

impl Pin {
    /// The sentences that say what the counts leave out: the rest of a specification that the pin
    /// counts by area, the rest of each file that it counts in part, and the service's other APIs.
    /// `None` when the pin counts all of its files and says that they hold every API of the service.
    pub(crate) fn uncounted(&self) -> Option<String> {
        let mut text = String::new();
        if !self.areas.is_empty() {
            let areas: Vec<&str> = self.areas.keys().map(String::as_str).collect();
            let _ = write!(
                text,
                "The list has selected operations from these areas: {}. The other operations of {}, including the rest of these areas, aren't listed or counted. ",
                areas.join(", "),
                self.name
            );
        }
        for (file, paths) in &self.only_paths {
            let name = file.rsplit('/').next().unwrap_or(file);
            let paths: Vec<String> = paths.iter().map(|path| format!("`{path}`")).collect();
            let _ = write!(
                text,
                "Only the operations of `{name}` under {} are counted. ",
                joined(&paths)
            );
        }
        match self.unpinned.as_deref() {
            None if !self.areas.is_empty() => {}
            None => text.push_str("The service may have more APIs, which aren't counted."),
            Some([]) => {}
            Some(names) => {
                let _ = write!(
                    text,
                    "More APIs have no pinned specification and aren't counted: {}.",
                    names.join(", ")
                );
            }
        }
        let text = text.trim_end();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// Whether the pin counts the operations of `file` at `path`: all of them, only those at a path
    /// in `areas`, or only those at a path in `only_paths` or below it.
    pub(crate) fn counts(&self, file: &str, path: &str) -> bool {
        if !self.areas.is_empty() {
            return self.areas.values().flatten().any(|only| only == path);
        }
        self.only_paths
            .get(file)
            .is_none_or(|paths| paths.iter().any(|only| under(only, path)))
    }

    /// The paths in `areas` that none of `operations` has, each with its area.
    pub(super) fn empty_areas<'a>(
        &'a self,
        operations: &'a [Operation],
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.areas
            .iter()
            .flat_map(|(area, paths)| paths.iter().map(move |path| (area.as_str(), path.as_str())))
            .filter(|(_, path)| !operations.iter().any(|operation| operation.path == *path))
    }

    /// The paths that `only_paths` gives `file` where none of `operations` is an operation of that
    /// file, at the path or below it.
    pub(super) fn empty_only_paths<'a>(
        &'a self,
        file: &'a str,
        operations: &'a [Operation],
    ) -> impl Iterator<Item = &'a str> {
        self.only_paths
            .get(file)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .filter(move |only| {
                !operations
                    .iter()
                    .any(|operation| operation.file == file && under(only, &operation.path))
            })
    }

    /// Whether the service's own code contains `file`, a path relative to the workspace.
    pub(crate) fn contains(&self, file: &str) -> bool {
        owned(&self.owns, file)
    }
}

/// A service in the registry without a `spec` entry.
pub(crate) struct Unpinned {
    /// The service's short name, which also names its folder under `docs/services/`.
    pub(crate) short: String,
    /// The path patterns of the service's own code: its registry `paths` and its provider crate.
    pub(crate) owns: Vec<String>,
}

impl Unpinned {
    /// Whether the service's own code contains `file`, a path relative to the workspace.
    pub(crate) fn contains(&self, file: &str) -> bool {
        owned(&self.owns, file)
    }
}

/// Whether one of the path patterns `owns` contains `file`.
fn owned(owns: &[String], file: &str) -> bool {
    owns.iter()
        .any(|pattern| azure_double_service_registry::matches(pattern, file))
}

/// Whether `path` is `only` or a path below it, with or without a query.
fn under(only: &str, path: &str) -> bool {
    path.strip_prefix(only)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
}

/// Reads the pin of each service in `registry` that has a `spec` entry, in registry order.
pub(crate) fn read(registry: &str) -> Result<Vec<Pin>, String> {
    let services = azure_double_service_registry::services(registry)
        .map_err(|error| format!("The service registry {error}."))?;
    let mut pins = Vec::new();
    for service in &services {
        let Some(spec) = azure_double_service_registry::spec(service)? else {
            continue;
        };
        let invalid = |error| format!("The registry entry of {} is invalid: {error}.", spec.short);
        let owns = owns(service).map_err(invalid)?;
        let name = service["name"]
            .as_str()
            .ok_or("`name` must be a string".to_owned())
            .map_err(invalid)?
            .to_owned();
        pins.push(Pin {
            service: name,
            short: spec.short,
            name: spec.name,
            repository: spec.repository,
            commit: spec.commit,
            api_version: spec.api_version,
            files: spec.files,
            only_paths: spec.only_paths,
            areas: spec.areas,
            optional_version: spec.optional_version,
            endpoint_paths: spec.endpoint_paths,
            unpinned: spec.unpinned,
            complete_as_of: spec.complete_as_of,
            owns,
        });
    }
    Ok(pins)
}

/// Reads each service in `registry` that has no `spec` entry, in registry order.
pub(crate) fn unpinned(registry: &str) -> Result<Vec<Unpinned>, String> {
    let services = azure_double_service_registry::services(registry)
        .map_err(|error| format!("The service registry {error}."))?;
    let mut found = Vec::new();
    for service in &services {
        if azure_double_service_registry::spec(service)?.is_some() {
            continue;
        }
        let short = service["short"]
            .as_str()
            .ok_or("A service in the registry has no `short` name.")?;
        found.push(Unpinned {
            short: short.to_owned(),
            owns: owns(service)
                .map_err(|error| format!("The registry entry of {short} is invalid: {error}."))?,
        });
    }
    Ok(found)
}

/// The path patterns of the code of the registry entry `service`.
fn owns(service: &Yaml) -> Result<Vec<String>, String> {
    let mut owns = azure_double_service_registry::paths(service)?;
    if let Some(name) = azure_double_service_registry::provider_crate(service)? {
        owns.push(format!("crates/{name}/**"));
    }
    Ok(owns)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = r#"
services:
  - short: plain
    name: No pin
    paths: [docs/services/plain/**]
  - short: vault
    name: Vault
    provider_crate: vault-provider
    paths:
      - docs/services/vault/**
      - crates/server/src/vault.rs
    spec:
      name: Vault secrets
      commit: 0123456789abcdef0123456789abcdef01234567
      api_version: "7.5"
      files:
        - specification/vault/stable/7.5/secrets.json
      optional_version: [GetSecret]
      endpoint_paths:
        Secrets: /{vault}
"#;

    #[test]
    fn only_services_with_a_spec_entry_are_pinned() {
        let pins = read(REGISTRY).unwrap();

        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].short, "vault");
        assert_eq!(pins[0].service, "Vault");
        assert_eq!(pins[0].name, "Vault secrets");
        assert_eq!(pins[0].api_version, "7.5");
        assert_eq!(
            pins[0].files,
            ["specification/vault/stable/7.5/secrets.json"]
        );
    }

    #[test]
    fn a_pin_contains_its_crate_and_its_paths() {
        let pin = &read(REGISTRY).unwrap()[0];

        assert_eq!(pin.optional_version, ["GetSecret"]);
        assert_eq!(
            pin.endpoint_paths,
            [("Secrets".to_owned(), "/{vault}".to_owned())]
        );
        assert!(pin.contains("crates/vault-provider/src/routing.rs"));
        assert!(pin.contains("crates/server/src/vault.rs"));
        assert!(!pin.contains("crates/vault-provider-other/src/lib.rs"));
        assert!(!pin.contains("crates/server/src/vault.rs.bak"));
    }

    #[test]
    fn a_pin_counts_only_the_operations_under_its_paths() {
        let file = "specification/vault/stable/7.5/secrets.json";
        let whole = &read(REGISTRY).unwrap()[0];
        let part = &read(&format!(
            "{REGISTRY}      only_paths:\n        {file}: [/secrets, /keys]\n      unpinned: []\n"
        ))
        .unwrap()[0];

        for path in ["/secrets", "/secrets/{name}", "/secrets?restore", "/keys"] {
            assert!(part.counts(file, path), "{path}");
        }
        assert!(!part.counts(file, "/secretsdeleted"));
        assert!(!part.counts(file, "/certificates"));
        assert!(whole.counts(file, "/certificates"));
        assert!(part.counts("other.json", "/certificates"));
        assert_eq!(
            part.uncounted().as_deref(),
            Some("Only the operations of `secrets.json` under `/secrets` and `/keys` are counted.")
        );
    }

    #[test]
    fn a_pin_counts_only_the_operations_at_the_paths_of_its_areas() {
        let file = "specification/vault/stable/7.5/secrets.json";
        let pin = &read(&format!(
            "{REGISTRY}      areas:\n        Secrets: [/secrets, '/secrets/{{name}}']\n        Keys: [/keys]\n"
        ))
        .unwrap()[0];

        for path in ["/secrets", "/secrets/{name}", "/keys"] {
            assert!(pin.counts(file, path), "{path}");
        }
        for path in ["/secrets/{name}/versions", "/keys/{name}", "/certificates"] {
            assert!(!pin.counts(file, path), "{path}");
        }
        assert_eq!(
            pin.uncounted().as_deref(),
            Some(
                "The list has selected operations from these areas: Keys, Secrets. The other operations of Vault secrets, including the rest of these areas, aren't listed or counted."
            )
        );
    }

    #[test]
    fn a_path_that_isnt_text_is_refused() {
        let numeric = REGISTRY.replace("- crates/server/src/vault.rs", "- 7");

        assert_eq!(
            read(&numeric).unwrap_err(),
            "The registry entry of vault is invalid: a path is text."
        );
    }

    #[test]
    fn an_unquoted_version_or_a_short_commit_is_refused() {
        let unquoted = REGISTRY.replace("\"7.5\"", "7.5");
        let short = REGISTRY.replace("0123456789abcdef0123456789abcdef01234567", "abcdef0");

        assert_eq!(
            read(&unquoted).unwrap_err(),
            "The registry entry of vault has no `api_version` string. Quote a value such as `7.5`."
        );
        assert_eq!(
            read(&short).unwrap_err(),
            "The spec pin of vault gives the commit `abcdef0`, which isn't a full commit hash."
        );
    }

    #[test]
    fn an_endpoint_path_must_start_with_a_slash_and_end_before_a_query() {
        for path in ["{vault}", "/{vault}/", "/{vault}?comp=list"] {
            let invalid = REGISTRY.replace("Secrets: /{vault}", &format!("Secrets: \"{path}\""));

            assert_eq!(
                read(&invalid).unwrap_err(),
                format!(
                    "The spec pin of vault gives Secrets the endpoint path `{path}`. Write a path that starts with `/` and has no trailing `/` or query."
                )
            );
        }
        let listed = REGISTRY.replace("Secrets: /{vault}", "Secrets: [\"/{vault}\"]");
        let sequence = REGISTRY.replace("        Secrets: /{vault}", "        - \"/{vault}\"");

        assert_eq!(
            read(&listed).unwrap_err(),
            "The spec pin of vault has an item in `endpoint_paths` that isn't an operation group and a path."
        );
        assert_eq!(
            read(&sequence).unwrap_err(),
            "The spec pin of vault has an `endpoint_paths` that isn't a mapping. Map each operation group to its path."
        );
    }
}
