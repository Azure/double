//! The service registry, `docs/services/services.yaml`: each service a step output can give as
//! a provider, by its short name, its name, and the other names step outputs use for it. A
//! `provided_by` must resolve to a registered service, so every run refers to the provider the
//! same way, and the pages that link to it agree on which service it is. Each service also lists
//! the paths its own code, documentation, and tests occupy: the paths a build of that service
//! may change.
use crate::{Defect, defect};
use std::{collections::BTreeMap, fs, path::Path};

/// The registry's path from the repository root.
pub(crate) const PATH: &str = "docs/services/services.yaml";

/// One registered service: its short name, its display name, every form that refers to it,
/// trimmed and lower case, the path patterns its files occupy, and whether it has a valid
/// `spec` pin.
struct Service {
    short: String,
    name: String,
    forms: Vec<String>,
    paths: Vec<String>,
    provider_crate: Option<String>,
    spec: bool,
}

/// The services the registry lists.
pub(crate) struct Registry {
    services: Vec<Service>,
    shared: Vec<String>,
}

/// The path pattern rules and matching, shared with `cargo xtask coverage`.
pub(crate) use azure_double_service_registry::{matches, pattern};

/// The path pattern of the acceptance suite of the service `short`.
pub(crate) fn acceptance(short: &str) -> String {
    format!("tests/acceptance/{short}/**")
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
        Self::parse(&text, &file.display().to_string())
    }

    /// The registry in `text`, read from `file`, under the same rules as [`Registry::load`].
    pub(crate) fn parse(text: &str, file: &str) -> Result<Self, String> {
        let entries = azure_double_service_registry::services(text)
            .map_err(|error| format!("{file} {error}"))?;
        let mut services = Vec::new();
        for entry in &entries {
            let (Some(short), Some(name)) = (entry["short"].as_str(), entry["name"].as_str())
            else {
                return Err(format!(
                    "{file}: every service needs a `short` and a `name`"
                ));
            };
            let aliases = entry["aliases"].as_vec().map_or(&[][..], Vec::as_slice);
            let forms = [short, name]
                .into_iter()
                .chain(aliases.iter().filter_map(|alias| alias.as_str()))
                .map(folded)
                .collect();
            let at = |error: String| format!("{file}: {short}: {error}");
            let paths = azure_double_service_registry::paths(entry).map_err(at)?;
            let provider_crate =
                azure_double_service_registry::provider_crate(entry).map_err(at)?;
            services.push(Service {
                short: short.trim().to_owned(),
                name: name.trim().to_owned(),
                forms,
                paths,
                provider_crate,
                // The step that fills the pin may leave it incomplete. Such a pin doesn't count,
                // and `cargo xtask coverage` reports what is wrong with it.
                spec: matches!(azure_double_service_registry::spec(entry), Ok(Some(_))),
            });
        }
        let shared = azure_double_service_registry::shared(text)
            .map_err(|error| format!("{file}: {error}"))?;
        Ok(Self { services, shared })
    }

    /// The files every service build may change, from the registry's `shared` list.
    pub(crate) fn shared(&self) -> &[String] {
        &self.shared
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

    /// Every form that refers to the service with short name `short`, trimmed and lower case.
    pub(crate) fn forms(&self, short: &str) -> &[String] {
        self.services
            .iter()
            .find(|service| service.short == short)
            .map_or(&[], |service| service.forms.as_slice())
    }

    /// The path patterns the service with short name `short` occupies.
    pub(crate) fn paths(&self, short: &str) -> &[String] {
        self.services
            .iter()
            .find(|service| service.short == short)
            .map_or(&[], |service| service.paths.as_slice())
    }

    /// Whether the service `short` lists its acceptance folder among its paths.
    pub(crate) fn owns_acceptance(&self, short: &str) -> bool {
        self.paths(short).contains(&acceptance(short))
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

    /// The provider crate directory of every service that registers one.
    pub(crate) fn crates(&self) -> impl Iterator<Item = &str> {
        self.services
            .iter()
            .filter_map(|service| service.provider_crate.as_deref())
    }

    /// Whether the registry gives the service `short` a valid `spec` pin, from which
    /// `cargo xtask coverage` writes the operations table of the service's page.
    pub(crate) fn pinned(&self, short: &str) -> bool {
        self.services
            .iter()
            .any(|service| service.short == short && service.spec)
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
