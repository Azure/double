//! Reads the REST specification pin of each service from the service registry.

use yaml_rust2::Yaml;

/// One service's pinned REST specification, from its `spec` entry in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pin {
    /// The service's short name, which also names its folder under `docs/services/`.
    pub(crate) short: String,
    /// The full commit of Azure/azure-rest-api-specs that the pin reads.
    pub(crate) commit: String,
    /// The API version Azure Double emulates.
    pub(crate) api_version: String,
    /// The specification files, relative to the specs repository.
    pub(crate) files: Vec<String>,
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
        let files: Vec<String> = spec["files"]
            .as_vec()
            .map(|files| {
                files
                    .iter()
                    .filter_map(Yaml::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if files.is_empty() {
            return Err(format!(
                "The spec pin of {short} lists no `files`. List each specification file it reads."
            ));
        }
        pins.push(Pin {
            api_version: field("api_version")?,
            commit,
            files,
            short,
        });
    }
    Ok(pins)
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
      commit: 0123456789abcdef0123456789abcdef01234567
      api_version: "7.5"
      files:
        - specification/vault/stable/7.5/secrets.json
"#;

    #[test]
    fn only_services_with_a_spec_entry_are_pinned() {
        let pins = read(REGISTRY).unwrap();

        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].short, "vault");
        assert_eq!(pins[0].api_version, "7.5");
        assert_eq!(
            pins[0].files,
            ["specification/vault/stable/7.5/secrets.json"]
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
}
