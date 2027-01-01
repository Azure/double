//! Reads the service registry, `docs/services/services.yaml`: its list of services, and the path
//! patterns of each one. Each service lists the paths its own code, documentation, and tests
//! occupy, and may name its provider crate. The factory's `prompts` check and
//! `cargo xtask coverage` read the registry with this crate, so both accept the same file and
//! patterns, match a file the same way, and accept the same `spec` pins. Both also read the
//! services page's coverage table, with [`coverage`], and its table of services that aren't
//! emulated, with [`not_emulated`].
//!
//! No shipped crate depends on this crate.

use std::collections::{BTreeMap, BTreeSet};

use yaml_rust2::{Yaml, YamlLoader};

pub mod coverage;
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

/// The GitHub repository that a `spec` pin without a `repository` reads.
pub const SPECS: &str = "Azure/azure-rest-api-specs";

/// The valid `spec` pin of a registry entry: the REST specification from which
/// `cargo xtask coverage` writes the operations table of the service's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// The service's short name.
    pub short: String,
    /// The specification's name, such as `Key Vault secrets`.
    pub name: String,
    /// The GitHub repository that holds the specification, as `owner/name`: [`SPECS`] unless the
    /// pin gives another.
    pub repository: String,
    /// The full commit of `repository` that the pin reads.
    pub commit: String,
    /// The API version Azure Double emulates.
    pub api_version: String,
    /// The specification files, relative to `repository`. There is at least one.
    pub files: Vec<String>,
    /// The paths whose operations the pin counts, for each of `files` that it counts only in part.
    pub only_paths: BTreeMap<String, Vec<String>>,
    /// The paths of each area whose operations the pin counts, when it counts only some areas of a
    /// large specification. Each path stands for itself, not for those below it.
    pub areas: BTreeMap<String, Vec<String>>,
    /// The operations whose final version capture a route may leave out.
    pub optional_version: Vec<String>,
    /// Each operation group with the path a request sends before the operation's path. The group `*`
    /// stands for every group without its own path.
    pub endpoint_paths: Vec<(String, String)>,
    /// The names of the service's APIs that the pin leaves out, or `None` when the pin doesn't
    /// say. An empty list says that `files` hold every API of the service.
    pub unpinned: Option<Vec<String>>,
    /// The last API version at which all of the service was implemented, or `None` when it never
    /// was or the pin has no earlier version to name.
    pub complete_as_of: Option<String>,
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
        repository: repository(spec, &short)?,
        api_version: field("api_version")?,
        only_paths: only_paths(spec, &short, &files)?,
        areas: areas(spec, &short)?,
        optional_version: list(spec, "optional_version", &short)?,
        endpoint_paths: endpoint_paths(spec, &short)?,
        unpinned: unpinned(spec, &short)?,
        complete_as_of: complete_as_of(spec, &short)?,
        commit,
        files,
        short,
    }))
}

/// The `repository` of the `spec` entry of `short`, or [`SPECS`] without the field.
fn repository(spec: &Yaml, short: &str) -> Result<String, String> {
    let value = &spec["repository"];
    if value.is_badvalue() {
        return Ok(SPECS.to_owned());
    }
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    value
        .as_str()
        .filter(|text| {
            text.split_once('/')
                .is_some_and(|(owner, name)| plain(owner) && plain(name))
        })
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "The spec pin of {short} has a `repository` that isn't a GitHub repository. Write its owner and name, such as `{SPECS}`."
            )
        })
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

/// The paths of each file in the `only_paths` mapping of the `spec` entry of `short`, whose pinned
/// files are `files`, or none without the field. A file without paths is an error, because the pin
/// would count none of its operations.
fn only_paths(
    spec: &Yaml,
    short: &str,
    files: &[String],
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let value = &spec["only_paths"];
    if value.is_badvalue() {
        return Ok(BTreeMap::new());
    }
    let malformed = || {
        format!(
            "The spec pin of {short} has an `only_paths` that doesn't map each file to a list of paths. Write the file from `files`, then the paths whose operations the pin counts."
        )
    };
    let mapping = value
        .as_hash()
        .filter(|mapping| !mapping.is_empty())
        .ok_or_else(malformed)?;
    mapping
        .iter()
        .map(|(file, paths)| {
            let file = file.as_str().ok_or_else(malformed)?;
            let paths = paths
                .as_vec()
                .filter(|paths| !paths.is_empty())
                .and_then(|paths| {
                    paths
                        .iter()
                        .map(|path| path.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(malformed)?;
            if !files.iter().any(|pinned| pinned == file) {
                return Err(format!(
                    "The spec pin of {short} gives paths in `only_paths` for {file}, which `files` doesn't list."
                ));
            }
            for path in &paths {
                if !plain_path(path) {
                    return Err(format!(
                        "The spec pin of {short} gives {file} the path `{path}` in `only_paths`. Write a path that starts with `/` and has no trailing `/` or query."
                    ));
                }
            }
            Ok((file.to_owned(), paths))
        })
        .collect()
}

/// The paths of each area in the `areas` mapping of the `spec` entry of `short`, or none without the
/// field. A path that is there twice is an error, because its operations would belong to two areas.
/// So is `only_paths` beside it, because each field alone says what the pin counts.
fn areas(spec: &Yaml, short: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    let value = &spec["areas"];
    if value.is_badvalue() {
        return Ok(BTreeMap::new());
    }
    if !spec["only_paths"].is_badvalue() {
        return Err(format!(
            "The spec pin of {short} has both `areas` and `only_paths`. Keep the one that says what the pin counts."
        ));
    }
    let malformed = || {
        format!(
            "The spec pin of {short} has an `areas` that doesn't map each area to a list of paths. Write the area's name, then the paths whose operations it holds."
        )
    };
    let mapping = value
        .as_hash()
        .filter(|mapping| !mapping.is_empty())
        .ok_or_else(malformed)?;
    let mut areas = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for (area, paths) in mapping {
        let area = area
            .as_str()
            .filter(|area| !area.trim().is_empty())
            .ok_or_else(malformed)?;
        let items = paths
            .as_vec()
            .filter(|paths| !paths.is_empty())
            .ok_or_else(malformed)?;
        let mut paths = Vec::new();
        for path in items {
            let path = path.as_str().ok_or_else(malformed)?;
            if !plain_path(path) {
                return Err(format!(
                    "The spec pin of {short} gives the area {area} the path `{path}` in `areas`. Write a path that starts with `/` and has no trailing `/` or query."
                ));
            }
            if !seen.insert(path) {
                return Err(format!(
                    "The spec pin of {short} lists the path `{path}` twice in `areas`. Give it to one area."
                ));
            }
            paths.push(path.to_owned());
        }
        areas.insert(area.to_owned(), paths);
    }
    Ok(areas)
}

/// Whether `path` starts with `/` and has no trailing `/` or query.
fn plain_path(path: &str) -> bool {
    path.starts_with('/') && !path.ends_with('/') && !path.contains('?')
}

/// The names in the `unpinned` list of the `spec` entry of `short`, or `None` without the field. A
/// value that isn't a list is an error, so that it can't pass for an empty one, and so is a blank
/// name.
fn unpinned(spec: &Yaml, short: &str) -> Result<Option<Vec<String>>, String> {
    match &spec["unpinned"] {
        Yaml::BadValue => Ok(None),
        Yaml::Array(_) => {
            let names = list(spec, "unpinned", short)?;
            if names.iter().any(|name| name.trim().is_empty()) {
                return Err(format!(
                    "The spec pin of {short} has a blank name in `unpinned`. Name the API, or remove the item."
                ));
            }
            Ok(Some(names))
        }
        _ => Err(format!(
            "The spec pin of {short} has an `unpinned` that isn't a list. List the APIs of the service that `files` leave out, or write `[]` when they leave out none."
        )),
    }
}

/// The version in `complete_as_of` of the `spec` entry of `short`, or `None` without the field. A
/// value that isn't a string is an error, because YAML reads an unquoted `7.10` as a number.
fn complete_as_of(spec: &Yaml, short: &str) -> Result<Option<String>, String> {
    match &spec["complete_as_of"] {
        Yaml::BadValue => Ok(None),
        Yaml::String(version) if !version.trim().is_empty() => Ok(Some(version.clone())),
        _ => Err(format!(
            "The spec pin of {short} has a `complete_as_of` that isn't an API version. Quote a value such as `7.5`."
        )),
    }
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
            if !plain_path(path) {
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
    fn a_pin_says_which_apis_it_leaves_out() {
        let read = |field: &str| {
            spec(&entry(&format!(
                "short: vault\nspec:\n  name: Vault\n  commit: 0123456789abcdef0123456789abcdef01234567\n  api_version: '7.5'\n  files: [a.json]\n{field}"
            )))
            .map(|spec| spec.expect("a pin").unpinned)
        };

        assert_eq!(read(""), Ok(None));
        assert_eq!(read("  unpinned: []\n"), Ok(Some(Vec::new())));
        assert_eq!(
            read("  unpinned: [Keys]\n"),
            Ok(Some(vec!["Keys".to_owned()]))
        );
        assert_eq!(
            read("  unpinned: [Keys, ' ']\n"),
            Err("The spec pin of vault has a blank name in `unpinned`. Name the API, or remove the item.".to_owned())
        );
        for field in ["  unpinned:\n", "  unpinned: none\n"] {
            assert_eq!(
                read(field),
                Err("The spec pin of vault has an `unpinned` that isn't a list. List the APIs of the service that `files` leave out, or write `[]` when they leave out none.".to_owned())
            );
        }
    }

    #[test]
    fn a_pin_can_name_another_repository() {
        let read = |field: &str| {
            spec(&entry(&format!(
                "short: vault\nspec:\n  name: Vault\n  commit: 0123456789abcdef0123456789abcdef01234567\n  api_version: '7.5'\n  files: [a.json]\n{field}"
            )))
            .map(|spec| spec.expect("a pin").repository)
        };

        assert_eq!(read(""), Ok("Azure/azure-rest-api-specs".to_owned()));
        assert_eq!(
            read("  repository: Contoso/vault_specs.v2\n"),
            Ok("Contoso/vault_specs.v2".to_owned())
        );
        for field in [
            "",
            " specs",
            " /specs",
            " Contoso/",
            " Contoso/..",
            " Contoso/specs/7.5",
            " https://github.com/Contoso/specs",
            " Contoso/specs?ref=main",
            " [Contoso/specs]",
        ] {
            assert_eq!(
                read(&format!("  repository:{field}\n")),
                Err("The spec pin of vault has a `repository` that isn't a GitHub repository. Write its owner and name, such as `Azure/azure-rest-api-specs`.".to_owned()),
                "{field}"
            );
        }
    }

    #[test]
    fn a_pin_can_count_part_of_a_file() {
        let read = |field: &str| {
            spec(&entry(&format!(
                "short: vault\nspec:\n  name: Vault\n  commit: 0123456789abcdef0123456789abcdef01234567\n  api_version: '7.5'\n  files: [a.json, b.json]\n{field}"
            )))
            .map(|spec| spec.expect("a pin").only_paths)
        };

        assert_eq!(read(""), Ok(BTreeMap::new()));
        assert_eq!(
            read("  only_paths: {b.json: [/keys, '/secrets/{name}']}\n"),
            Ok(BTreeMap::from([(
                "b.json".to_owned(),
                vec!["/keys".to_owned(), "/secrets/{name}".to_owned()]
            )]))
        );
        for field in [
            "",
            " {}",
            " [/keys]",
            " {b.json: /keys}",
            " {b.json: []}",
            " {b.json: [7]}",
            " {7: [/keys]}",
        ] {
            assert_eq!(
                read(&format!("  only_paths:{field}\n")),
                Err("The spec pin of vault has an `only_paths` that doesn't map each file to a list of paths. Write the file from `files`, then the paths whose operations the pin counts.".to_owned()),
                "{field}"
            );
        }
        assert_eq!(
            read("  only_paths: {c.json: [/keys]}\n"),
            Err("The spec pin of vault gives paths in `only_paths` for c.json, which `files` doesn't list.".to_owned())
        );
        for path in ["", "/", "keys", "/keys/", "/keys?comp=list"] {
            assert_eq!(
                read(&format!("  only_paths: {{b.json: ['/keys', '{path}']}}\n")),
                Err(format!(
                    "The spec pin of vault gives b.json the path `{path}` in `only_paths`. Write a path that starts with `/` and has no trailing `/` or query."
                ))
            );
        }
    }

    #[test]
    fn a_pin_can_count_some_areas() {
        let read = |field: &str| {
            spec(&entry(&format!(
                "short: vault\nspec:\n  name: Vault\n  commit: 0123456789abcdef0123456789abcdef01234567\n  api_version: '7.5'\n  files: [a.json]\n{field}"
            )))
            .map(|spec| spec.expect("a pin").areas)
        };

        assert_eq!(read(""), Ok(BTreeMap::new()));
        assert_eq!(
            read("  areas: {Keys: [/keys, '/keys/{name}'], Secrets: [/secrets]}\n"),
            Ok(BTreeMap::from([
                (
                    "Keys".to_owned(),
                    vec!["/keys".to_owned(), "/keys/{name}".to_owned()]
                ),
                ("Secrets".to_owned(), vec!["/secrets".to_owned()])
            ]))
        );
        for field in [
            "",
            " {}",
            " [/keys]",
            " {Keys: /keys}",
            " {Keys: []}",
            " {Keys: [7]}",
            " {' ': [/keys]}",
        ] {
            assert_eq!(
                read(&format!("  areas:{field}\n")),
                Err("The spec pin of vault has an `areas` that doesn't map each area to a list of paths. Write the area's name, then the paths whose operations it holds.".to_owned()),
                "{field}"
            );
        }
        assert_eq!(
            read("  areas: {Keys: [/keys/]}\n"),
            Err("The spec pin of vault gives the area Keys the path `/keys/` in `areas`. Write a path that starts with `/` and has no trailing `/` or query.".to_owned())
        );
        assert_eq!(
            read("  areas: {Keys: [/keys], Secrets: [/secrets, /keys]}\n"),
            Err("The spec pin of vault lists the path `/keys` twice in `areas`. Give it to one area.".to_owned())
        );
        assert_eq!(
            read("  areas: {Keys: [/keys]}\n  only_paths: {a.json: [/keys]}\n"),
            Err("The spec pin of vault has both `areas` and `only_paths`. Keep the one that says what the pin counts.".to_owned())
        );
    }

    #[test]
    fn a_pin_names_the_last_version_the_service_was_complete_at() {
        let read = |field: &str| {
            spec(&entry(&format!(
                "short: vault\nspec:\n  name: Vault\n  commit: 0123456789abcdef0123456789abcdef01234567\n  api_version: '7.6'\n  files: [a.json]\n{field}"
            )))
            .map(|spec| spec.expect("a pin").complete_as_of)
        };

        assert_eq!(read(""), Ok(None));
        assert_eq!(
            read("  complete_as_of: '7.5'\n"),
            Ok(Some("7.5".to_owned()))
        );
        for field in ["", " 7.5", " ' '", " ['7.5']"] {
            assert_eq!(
                read(&format!("  complete_as_of:{field}\n")),
                Err("The spec pin of vault has a `complete_as_of` that isn't an API version. Quote a value such as `7.5`.".to_owned()),
                "{field}"
            );
        }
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
