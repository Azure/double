//! Reads the REST specification pin of each service from the service registry.

use yaml_rust2::Yaml;

/// One service's pinned REST specification, from its `spec` entry in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pin {
    /// The service's short name, which also names its folder under `docs/services/`.
    pub(crate) short: String,
    /// The service's name in the registry, such as `Azure Key Vault`.
    pub(crate) service: String,
    /// The specification's name in the findings and on the page, such as `Key Vault secrets`.
    pub(crate) name: String,
    /// The full commit of Azure/azure-rest-api-specs that the pin reads.
    pub(crate) commit: String,
    /// The API version Azure Double emulates.
    pub(crate) api_version: String,
    /// The specification files, relative to the specs repository.
    pub(crate) files: Vec<String>,
    /// The operations whose final version capture a route may leave out, from `optional_version`.
    pub(crate) optional_version: Vec<String>,
    /// The path a request sends before an operation's specification path, for each group of
    /// operations, from `endpoint_paths`: the group is the text of the operation ID before its first
    /// `_`, and the path is the part of the specification's host template that a request sends in
    /// its path, such as `/{account}/{queue}`.
    pub(crate) endpoint_paths: Vec<(String, String)>,
    /// The path patterns of the service's own code: its registry `paths` and its provider crate.
    pub(crate) owns: Vec<String>,
}

impl Pin {
    /// Whether the service's own code contains `file`, a path relative to the workspace.
    pub(crate) fn contains(&self, file: &str) -> bool {
        self.owns
            .iter()
            .any(|pattern| azure_double_service_registry::matches(pattern, file))
    }
}

/// Reads the pin of each service in `registry` that has a `spec` entry, in registry order.
pub(crate) fn read(registry: &str) -> Result<Vec<Pin>, String> {
    let services = azure_double_service_registry::services(registry)
        .map_err(|error| format!("The service registry {error}."))?;
    let mut pins = Vec::new();
    for service in &services {
        let spec = &service["spec"];
        if spec.is_badvalue() {
            continue;
        }
        let short = text(service, "short", "a service")?;
        let field = |key| text(spec, key, &short);
        let commit = field("commit")?;
        if commit.len() != 40 || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!(
                "The spec pin of {short} gives the commit `{commit}`, which isn't a full commit hash."
            ));
        }
        let files = list(spec, "files", &short)?;
        if files.is_empty() {
            return Err(format!(
                "The spec pin of {short} lists no `files`. List each specification file it reads."
            ));
        }
        let invalid = |error| format!("The registry entry of {short} is invalid: {error}.");
        let mut owns = azure_double_service_registry::paths(service).map_err(invalid)?;
        if let Some(name) =
            azure_double_service_registry::provider_crate(service).map_err(invalid)?
        {
            owns.push(format!("crates/{name}/**"));
        }
        pins.push(Pin {
            service: text(service, "name", &short)?,
            name: field("name")?,
            api_version: field("api_version")?,
            optional_version: list(spec, "optional_version", &short)?,
            endpoint_paths: endpoint_paths(spec, &short)?,
            commit,
            files,
            owns,
            short,
        });
    }
    Ok(pins)
}

/// The strings in the list at `key` in the `spec` entry of `short`, or none when it has no such
/// list.
fn list(spec: &Yaml, key: &str, short: &str) -> Result<Vec<String>, String> {
    spec[key]
        .as_vec()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|item| {
            item.as_str().map(str::to_owned).ok_or_else(|| {
                format!("The spec pin of {short} has an item in `{key}` that isn't a string.")
            })
        })
        .collect()
}

/// The group and path of each item in the `endpoint_paths` mapping of the `spec` entry of `short`,
/// or none when it has no such mapping.
fn endpoint_paths(spec: &Yaml, short: &str) -> Result<Vec<(String, String)>, String> {
    let value = &spec["endpoint_paths"];
    if value.is_badvalue() {
        return Ok(Vec::new());
    }
    let Some(mapping) = value.as_hash() else {
        return Err(format!(
            "The spec pin of {short} has an `endpoint_paths` that isn't a mapping. Map each operation group to its path."
        ));
    };
    mapping
        .iter()
        .map(|(group, path)| {
            let (Some(group), Some(path)) = (group.as_str(), path.as_str()) else {
                return Err(format!(
                    "The spec pin of {short} has an item in `endpoint_paths` that isn't an operation group and a path."
                ));
            };
            if !path.starts_with('/') || path.ends_with('/') || path.contains('?') {
                return Err(format!(
                    "The spec pin of {short} gives {group} the endpoint path `{path}`. Write a path that starts with `/` and has no trailing `/` or query."
                ));
            }
            Ok((group.to_owned(), path.to_owned()))
        })
        .collect()
}

/// The string at `key` in `entry`, or an error that names the field and its owner.
fn text(entry: &Yaml, key: &str, owner: &str) -> Result<String, String> {
    entry[key].as_str().map(str::to_owned).ok_or_else(|| {
        format!("The registry entry of {owner} has no `{key}` string. Quote a value such as `7.5`.")
    })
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
