//! How Azure Double names its services, which `start`, `certificate names`, and `init` share.
//! The default serves each service at `https://localhost:<port>` with the public cloud's
//! identities. Azure Double's own cloud, chosen with `--addressing named`, serves each service at
//! `https://<service>.<name-suffix>:<port>` with identities derived from the name suffix.

use azure_double_provider::Host;
use azure_double_provider::cloud::{CloudProfile, DEFAULT_SUFFIX};

pub(super) const ADDRESSING_OPTION: &str = "--addressing";
pub(super) const NAME_SUFFIX_OPTION: &str = "--name-suffix";

/// The services each addressing serves over HTTPS by default, with their documented ports.
pub(super) const ADDRESSED: [(Host, u16); 4] = [
    (Host::ResourceManager, 7401),
    (Host::Authority, 7402),
    (Host::Graph, 7403),
    (Host::KeyVault, 7404),
];

/// What `--addressing` and `--name-suffix` say.
#[derive(Default)]
pub(super) struct AddressingOptions {
    named: bool,
    suffix: Option<String>,
}

impl AddressingOptions {
    /// Records an `--addressing` value, or names what's wrong with it.
    pub(super) fn set_addressing(&mut self, value: Option<&str>) -> Result<(), &'static str> {
        match value {
            Some("localhost") => self.named = false,
            Some("named") => self.named = true,
            _ => return Err("Invalid addressing"),
        }
        Ok(())
    }

    /// Records a `--name-suffix` value, or names what's wrong with it. [`Self::profile`] checks
    /// the suffix itself.
    pub(super) fn set_name_suffix(&mut self, value: Option<&str>) -> Result<(), &'static str> {
        match value {
            Some(suffix) => {
                self.suffix = Some(suffix.to_owned());
                Ok(())
            }
            None => Err("Invalid name suffix"),
        }
    }

    /// The cloud profile the options choose: the public profile for the default, or Azure
    /// Double's own cloud under the name suffix. An `Err` holds the usage problem as a sentence.
    pub(super) fn profile(&self) -> Result<CloudProfile, String> {
        if !self.named {
            return match self.suffix {
                Some(_) => Err(format!(
                    "{NAME_SUFFIX_OPTION} needs {ADDRESSING_OPTION} named, since only Azure \
                     Double's own cloud names its services under a suffix."
                )),
                None => Ok(CloudProfile::public()),
            };
        }
        CloudProfile::azure_double(self.suffix.as_deref().unwrap_or(DEFAULT_SUFFIX)).map_err(
            |error| {
                let error = error.to_string();
                let mut chars = error.chars();
                let first = chars.next().map(|c| c.to_ascii_uppercase());
                format!(
                    "{}{}.",
                    first.into_iter().collect::<String>(),
                    chars.as_str()
                )
            },
        )
    }
}

/// The suffix every name a run serves, other than `localhost`, ends in. The default serves only
/// `localhost` by default, and accepts names under the default suffix when an origin option asks.
pub(super) fn name_suffix(cloud: &CloudProfile) -> &str {
    cloud.suffix.as_deref().unwrap_or(DEFAULT_SUFFIX)
}

/// The host that `host` listens at by default under `cloud`, if it listens on HTTPS by default:
/// `localhost` for each service in [`ADDRESSED`] but Key Vault under the default, and the
/// profile's address for each under Azure Double's own cloud, with `*.` before Key Vault's DNS
/// suffix so every vault has its own name.
pub(super) fn default_host(cloud: &CloudProfile, host: Host) -> Option<String> {
    if cloud.suffix.is_none() {
        return matches!(host, Host::ResourceManager | Host::Authority | Host::Graph)
            .then(|| "localhost".to_owned());
    }
    match host {
        Host::ResourceManager => cloud.resource_manager_host.clone(),
        Host::Authority => cloud.authority_host.clone(),
        Host::Graph => cloud.graph_host.clone(),
        Host::KeyVault => cloud
            .key_vault_dns_suffix
            .as_ref()
            .map(|suffix| format!("*.{suffix}")),
        _ => None,
    }
}

/// The origin that `host` serves at by default under `cloud`, without a final `/`, if
/// [`default_host`] gives it a host.
pub(super) fn default_origin(cloud: &CloudProfile, host: Host) -> Option<String> {
    let (_, port) = ADDRESSED.iter().find(|(addressed, _)| *addressed == host)?;
    Some(format!("https://{}:{port}", default_host(cloud, host)?))
}
