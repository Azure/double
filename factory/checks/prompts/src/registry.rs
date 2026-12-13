//! The service registry, `docs/services/services.yaml`: each service the factory emulates, by
//! its short name, its name, and the other names step outputs use for it. A `provided_by` must
//! name a registered service, so the run that builds the provider and the pages that link to it
//! agree on which service it is.
use crate::{Defect, defect};
use std::{collections::BTreeMap, fs, path::Path};
use yaml_rust2::YamlLoader;

/// The registry's path from the repository root.
pub(crate) const PATH: &str = "docs/services/services.yaml";

/// One registered service: its short name, its display name, and every form that names it,
/// trimmed and lower case.
struct Service {
    short: String,
    name: String,
    forms: Vec<String>,
    inventory: Option<String>,
}

/// The services the registry lists.
pub(crate) struct Registry {
    services: Vec<Service>,
}

/// `name` in the form registry entries are compared in.
fn folded(name: &str) -> String {
    name.trim().to_lowercase()
}

impl Registry {
    /// Each registered provider, in registry order; this is not the Azure inventory.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.services
            .iter()
            .map(|service| (service.short.as_str(), service.name.as_str()))
    }

    /// The dated inventory entry this provider implements.
    pub(crate) fn inventory(&self, short: &str) -> Option<&str> {
        self.services
            .iter()
            .find(|service| service.short == short)?
            .inventory
            .as_deref()
    }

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
            services.push(Service {
                short: short.trim().to_owned(),
                name: name.trim().to_owned(),
                forms,
                inventory: entry["inventory"].as_str().map(str::to_owned),
            });
        }
        Ok(Self { services })
    }

    /// The short name of the service `name` names: its short name, its name, or an alias,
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

    /// Whether `provider` names the service a run's `service` text describes.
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
