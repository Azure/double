//! Reads the service registry, `docs/services/services.yaml`: its list of services, and the path
//! patterns of each one. Each service lists the paths its own code, documentation, and tests
//! occupy, and may name its provider crate. The factory's `prompts` check and
//! `cargo xtask coverage` read the registry with this crate, so both accept the same file and
//! patterns and match a file the same way.
//!
//! No shipped crate depends on this crate.

use yaml_rust2::{Yaml, YamlLoader};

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
