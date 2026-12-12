//! The service registry, `docs/services/services.yaml`: each service the factory emulates, by
//! its short name, its name, and the other names step outputs use for it. A `provided_by` must
//! name a registered service, so the run that builds the provider and the pages that link to it
//! agree on which service it is.
use std::{fs, path::Path};
use yaml_rust2::YamlLoader;

/// One registered service: its short name and every form that names it, trimmed and lower case.
struct Service {
    short: String,
    forms: Vec<String>,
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
    /// The registry in the repository the workflow belongs to. A registry that is missing,
    /// unparsable, or lists no service stops the check, since no provider could be resolved.
    pub(crate) fn load(workflow: &Path) -> Result<Self, String> {
        let file = crate::workflow::root(workflow).join("docs/services/services.yaml");
        let text = fs::read_to_string(&file)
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
                forms,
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
}
