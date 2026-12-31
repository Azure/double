//! Reads the service registry, `docs/services/services.yaml`: its list of services, and the path
//! patterns of each one. Each service lists the paths its own code, documentation, and tests
//! occupy, and may name its provider crate. The factory's `prompts` check and
//! `cargo xtask coverage` read the registry with this crate, so both accept the same file and
//! patterns, match a file the same way, and accept the same `spec` pins. Both also read the
//! services page's table of services that aren't emulated, with [`not_emulated`].
//!
//! No shipped crate depends on this crate.

use yaml_rust2::{Yaml, YamlLoader};

pub mod not_emulated;

/// The service entries of the registry text `text`, in file order. Each caller reads the fields
/// it needs from each entry.
///
/// # Errors
///
/// Returns `isn't YAML: <reason>` when the text doesn't parse, `holds more than one YAML
/// document` when it holds several, which a reader of only the first would ignore past it, and
/// `lists no services` when its document has no nonempty `services` list. The caller names the
/// file before it.
pub fn services(text: &str) -> Result<Vec<Yaml>, String> {
    let documents =
        YamlLoader::load_from_str(text).map_err(|error| format!("isn't YAML: {error}"))?;
    if documents.len() > 1 {
        return Err("holds more than one YAML document".to_owned());
    }
    documents
        .first()
        .and_then(|document| document["services"].as_vec())
        .filter(|entries| !entries.is_empty())
        .cloned()
        .ok_or_else(|| "lists no services".to_owned())
}

/// Whether `pattern` is a repository-relative path pattern: an exact file path, or a directory
/// followed by `/**` for every file under it. No other wildcard is accepted.
///
/// # Errors
///
/// Returns a description of the pattern when it is neither form.
pub fn pattern(pattern: &str) -> Result<(), String> {
    let exact = pattern.strip_suffix("/**").unwrap_or(pattern);
    let valid = !exact.is_empty()
        && !exact.contains(['*', '\\', '?', '['])
        && !exact.starts_with('/')
        && exact
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if valid {
        Ok(())
    } else {
        Err(format!(
            "`{pattern}` isn't a repository-relative file path or `<directory>/**`"
        ))
    }
}

/// Whether `path`, relative to the repository and separated by `/`, matches `pattern`.
#[must_use]
pub fn matches(pattern: &str, path: &str) -> bool {
    match pattern.strip_suffix("/**") {
        Some(directory) => path
            .strip_prefix(directory)
            .is_some_and(|rest| rest.starts_with('/')),
        None => path == pattern,
    }
}

/// The `paths` of a registry entry, each checked with [`pattern`]. An entry without `paths`
/// occupies none.
///
/// # Errors
///
/// Returns the problem when a path isn't text or isn't a valid pattern.
pub fn paths(service: &Yaml) -> Result<Vec<String>, String> {
    let mut paths = Vec::new();
    for path in service["paths"].as_vec().map_or(&[][..], Vec::as_slice) {
        let path = path.as_str().ok_or("a path is text")?;
        pattern(path)?;
        paths.push(path.to_owned());
    }
    Ok(paths)
}

/// The registry's top-level `shared` paths: the files every service build may change, each
/// checked with [`pattern`]. A registry without `shared` lists none.
///
/// # Errors
///
/// Returns `isn't YAML: <reason>` when the text doesn't parse, and otherwise the problem when
/// `shared` isn't a list of valid patterns.
pub fn shared(text: &str) -> Result<Vec<String>, String> {
    let documents =
        YamlLoader::load_from_str(text).map_err(|error| format!("isn't YAML: {error}"))?;
    let mut paths = Vec::new();
    for path in documents
        .first()
        .and_then(|document| document["shared"].as_vec())
        .map_or(&[][..], Vec::as_slice)
    {
        let path = path.as_str().ok_or("a `shared` path is text")?;
        pattern(path).map_err(|error| format!("`shared`: {error}"))?;
        paths.push(path.to_owned());
    }
    Ok(paths)
}

/// The `provider_crate` of a registry entry: one crate directory name under `crates/`, of
/// lowercase ASCII letters, digits, and hyphens, or `None` when the entry names none.
///
/// # Errors
///
/// Returns the problem when the field is there but isn't such a name.
pub fn provider_crate(service: &Yaml) -> Result<Option<String>, String> {
    match &service["provider_crate"] {
        Yaml::BadValue => Ok(None),
        Yaml::String(directory)
            if !directory.is_empty()
                && directory.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                }) =>
        {
            Ok(Some(directory.clone()))
        }
        _ => Err("`provider_crate` must be a crate directory name".to_owned()),
    }
}

/// The valid `spec` pin of a registry entry: the REST specification from which
/// `cargo xtask coverage` writes the operations table of the service's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// The service's short name.
    pub short: String,
    /// The specification's name, such as `Key Vault secrets`.
    pub name: String,
    /// The full commit of Azure/azure-rest-api-specs that the pin reads.
    pub commit: String,
    /// The API version Azure Double emulates.
    pub api_version: String,
    /// The specification files, relative to the specs repository. There is at least one.
    pub files: Vec<String>,
    /// The operations whose final version capture a route may leave out.
    pub optional_version: Vec<String>,
    /// Each operation group with the path a request sends before the operation's path.
    pub endpoint_paths: Vec<(String, String)>,
}

/// The `spec` pin of a registry entry, or `None` when the entry has no `spec`.
///
/// # Errors
///
/// Returns a sentence that names the service and the problem when the pin is incomplete or a
/// field of it is invalid.
pub fn spec(service: &Yaml) -> Result<Option<Spec>, String> {
    let spec = &service["spec"];
    if spec.is_badvalue() {
        return Ok(None);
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
    Ok(Some(Spec {
        name: field("name")?,
        api_version: field("api_version")?,
        optional_version: list(spec, "optional_version", &short)?,
        endpoint_paths: endpoint_paths(spec, &short)?,
        commit,
        files,
        short,
    }))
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

    fn entry(text: &str) -> Yaml {
        YamlLoader::load_from_str(text).expect("YAML").remove(0)
    }

    #[test]
    fn the_registry_lists_its_services() {
        let entries = services("services:\n  - short: arm\n  - short: vault\n").expect("services");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1]["short"].as_str(), Some("vault"));
        assert_eq!(
            services("services: []\n"),
            Err("lists no services".to_owned())
        );
        assert!(
            services("services: [")
                .expect_err("not YAML")
                .starts_with("isn't YAML: ")
        );
        assert_eq!(
            services("services:\n  - short: arm\n---\nservices:\n  - short: vault\n"),
            Err("holds more than one YAML document".to_owned())
        );
    }

    #[test]
    fn a_pattern_is_a_file_or_a_folder_of_files() {
        assert_eq!(pattern("docs/services/arm/**"), Ok(()));
        assert_eq!(pattern("crates/azure-double/src/graph.rs"), Ok(()));
        for invalid in [
            "",
            "/docs/**",
            "docs/*.md",
            "docs/../x",
            "docs//x",
            "docs\\x",
        ] {
            assert!(pattern(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn a_folder_pattern_matches_only_files_under_the_folder() {
        assert!(matches(
            "docs/services/arm/**",
            "docs/services/arm/README.md"
        ));
        assert!(!matches(
            "docs/services/arm/**",
            "docs/services/armada/README.md"
        ));
        assert!(!matches("docs/services/arm/**", "docs/services/arm"));
        assert!(matches("crates/a/src/lib.rs", "crates/a/src/lib.rs"));
        assert!(!matches("crates/a/src/lib.rs", "crates/a/src/lib.rs.bak"));
    }

    #[test]
    fn paths_and_provider_crate_are_checked() {
        let service = entry("paths: [docs/services/vault/**]\nprovider_crate: vault-provider\n");
        assert_eq!(
            paths(&service),
            Ok(vec!["docs/services/vault/**".to_owned()])
        );
        assert_eq!(
            provider_crate(&service),
            Ok(Some("vault-provider".to_owned()))
        );
        assert_eq!(paths(&entry("short: x\n")), Ok(Vec::new()));
        assert_eq!(provider_crate(&entry("short: x\n")), Ok(None));
        assert_eq!(
            paths(&entry("paths: [7]\n")),
            Err("a path is text".to_owned())
        );
        assert_eq!(
            provider_crate(&entry("provider_crate: Vault_Provider\n")),
            Err("`provider_crate` must be a crate directory name".to_owned())
        );
    }

    #[test]
    fn a_spec_pin_is_complete_or_refused() {
        let pin = "short: vault\nspec:\n  name: Vault secrets\n  commit: 0123456789abcdef0123456789abcdef01234567\n  api_version: \"7.5\"\n  files: [secrets.json]\n";
        let valid = spec(&entry(pin)).expect("a pin").expect("a spec");
        assert_eq!(valid.short, "vault");
        assert_eq!(valid.files, ["secrets.json"]);
        assert_eq!(spec(&entry("short: vault\n")), Ok(None));
        for (part, problem) in [
            ("  name: Vault secrets\n", "`name`"),
            (
                "  commit: 0123456789abcdef0123456789abcdef01234567\n",
                "`commit`",
            ),
            ("  api_version: \"7.5\"\n", "`api_version`"),
            ("  files: [secrets.json]\n", "`files`"),
        ] {
            let error = spec(&entry(&pin.replace(part, ""))).expect_err(part);
            assert!(error.contains(problem), "{error}");
        }
    }

    #[test]
    fn shared_paths_are_a_checked_list_that_may_be_absent() {
        assert_eq!(
            shared("shared: [Cargo.lock, docs/a/**]\nservices: []\n"),
            Ok(vec!["Cargo.lock".to_owned(), "docs/a/**".to_owned()])
        );
        assert_eq!(shared("services: []\n"), Ok(Vec::new()));
        assert!(
            shared("shared: [\"docs/*.md\"]\n").is_err_and(|error| error.starts_with("`shared`: "))
        );
        assert_eq!(
            shared("shared: [7]\n"),
            Err("a `shared` path is text".to_owned())
        );
    }
}
