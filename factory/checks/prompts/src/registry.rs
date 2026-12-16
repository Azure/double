//! The service registry, `docs/services/services.yaml`: each service a step output can give as
//! a provider, by its short name, its name, and the other names step outputs use for it. A
//! `provided_by` must resolve to a registered service, so every run refers to the provider the
//! same way, and the pages that link to it agree on which service it is. Each service also lists
//! the paths its own code, documentation, and tests occupy: the paths a build of that service
//! may change.
use crate::{Defect, defect};
use std::{collections::BTreeMap, fs, path::Path};
use yaml_rust2::{Yaml, YamlLoader};

/// The registry's path from the repository root.
pub(crate) const PATH: &str = "docs/services/services.yaml";

/// One registered service: its short name, its display name, every form that refers to it,
/// trimmed and lower case, and the path patterns its files occupy.
struct Service {
    short: String,
    name: String,
    forms: Vec<String>,
    paths: Vec<String>,
    provider_crate: Option<String>,
}

/// The services the registry lists.
pub(crate) struct Registry {
    services: Vec<Service>,
}

/// Whether `pattern` is a repository-relative path pattern: an exact file path, or a directory
/// followed by `/**` for every file under it. No other wildcard is accepted.
pub(crate) fn pattern(pattern: &str) -> Result<(), String> {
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
pub(crate) fn matches(pattern: &str, path: &str) -> bool {
    match pattern.strip_suffix("/**") {
        Some(directory) => path
            .strip_prefix(directory)
            .is_some_and(|rest| rest.starts_with('/')),
        None => path == pattern,
    }
}

/// `name` in the form registry entries are compared in.
fn folded(name: &str) -> String {
    name.trim().to_lowercase()
}

impl Registry {
    /// The registry in the repository the workflow belongs to. A registry that is missing,
    /// unparsable, or lists no service stops the check, since no provider could be resolved.
    pub(crate) fn load(workflow: &Path) -> Result<Self, String> {
        Self::read(&crate::workflow::root(workflow).join(PATH))
    }

    /// The registry in `file`, under the same rules as [`Registry::load`].
    pub(crate) fn read(file: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        let docs = YamlLoader::load_from_str(&text)
            .map_err(|error| format!("{} isn't YAML: {error}", file.display()))?;
        let entries = docs
            .first()
            .and_then(|doc| doc["services"].as_vec())
            .filter(|entries| !entries.is_empty())
            .ok_or_else(|| format!("{} lists no services", file.display()))?;
        let mut services = Vec::new();
        for entry in entries {
            let (Some(short), Some(name)) = (entry["short"].as_str(), entry["name"].as_str())
            else {
                return Err(format!(
                    "{}: every service needs a `short` and a `name`",
                    file.display()
                ));
            };
            let aliases = entry["aliases"].as_vec().map_or(&[][..], Vec::as_slice);
            let forms = [short, name]
                .into_iter()
                .chain(aliases.iter().filter_map(|alias| alias.as_str()))
                .map(folded)
                .collect();
            let mut paths = Vec::new();
            for path in entry["paths"].as_vec().map_or(&[][..], Vec::as_slice) {
                let path = path
                    .as_str()
                    .ok_or_else(|| format!("{}: {short}: a path is text", file.display()))?;
                pattern(path).map_err(|error| format!("{}: {short}: {error}", file.display()))?;
                paths.push(path.to_owned());
            }
            let provider_crate = match &entry["provider_crate"] {
                Yaml::BadValue => None,
                Yaml::String(directory)
                    if !directory.is_empty()
                        && directory.bytes().all(|byte| {
                            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                        }) =>
                {
                    Some(directory.clone())
                }
                _ => {
                    return Err(format!(
                        "{}: {short}: `provider_crate` must be a crate directory name",
                        file.display()
                    ));
                }
            };
            services.push(Service {
                short: short.trim().to_owned(),
                name: name.trim().to_owned(),
                forms,
                paths,
                provider_crate,
            });
        }
        Ok(Self { services })
    }

    /// The short name of the service `name` refers to: its short name, its name, or an alias,
    /// trimmed and in any case. Nothing else resolves.
    pub(crate) fn resolve(&self, name: &str) -> Option<&str> {
        let name = folded(name);
        self.services
            .iter()
            .find(|service| service.forms.contains(&name))
            .map(|service| service.short.as_str())
    }

    /// The short name of the service a run's `service` text describes: one of its forms, or a
    /// form followed by the narrower feature the run builds, as `Azure Key Vault secrets`.
    pub(crate) fn serving(&self, service: &str) -> Option<&str> {
        let service = folded(service);
        self.services
            .iter()
            .filter_map(|entry| {
                entry
                    .forms
                    .iter()
                    .filter(|form| {
                        service == **form
                            || service
                                .strip_prefix(form.as_str())
                                .is_some_and(|rest| rest.starts_with(' '))
                    })
                    .map(String::len)
                    .max()
                    .map(|length| (length, entry.short.as_str()))
            })
            .max_by_key(|(length, _)| *length)
            .map(|(_, short)| short)
    }

    /// The path patterns the service with short name `short` occupies.
    pub(crate) fn paths(&self, short: &str) -> &[String] {
        self.services
            .iter()
            .find(|service| service.short == short)
            .map_or(&[], |service| service.paths.as_slice())
    }

    /// The crate directory explicitly registered to this service, if any.
    pub(crate) fn provider_crate(&self, short: &str) -> Option<&str> {
        self.services
            .iter()
            .find(|service| service.short == short)?
            .provider_crate
            .as_deref()
    }

    /// Whether `provider` refers to the service a run's `service` text describes.
    pub(crate) fn is_self(&self, provider: &str, service: &str) -> bool {
        provider.trim().eq_ignore_ascii_case(service.trim())
            || self
                .resolve(provider)
                .is_some_and(|short| self.serving(service) == Some(short))
    }

    /// The display name of the service registered under `short`.
    pub(crate) fn name(&self, short: &str) -> Option<&str> {
        self.services
            .iter()
            .find(|service| service.short == short)
            .map(|service| service.name.as_str())
    }

    /// Whether `short` is a registered short name, exactly.
    pub(crate) fn has_short(&self, short: &str) -> bool {
        self.name(short).is_some()
    }

    /// A `registry-duplicate` defect for each form that names more than one entry, including a
    /// short name two entries share.
    pub(crate) fn duplicates(&self) -> Vec<Defect> {
        let mut owners: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (entry, service) in self.services.iter().enumerate() {
            for form in &service.forms {
                let found = owners.entry(form.as_str()).or_default();
                if !found.contains(&entry) {
                    found.push(entry);
                }
            }
        }
        owners
            .into_iter()
            .filter(|(_, found)| found.len() > 1)
            .map(|(form, _)| defect("registry-duplicate", form))
            .collect()
    }
}
