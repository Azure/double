//! The one definition of the clouds Azure Double serves: the sign-in authority, Resource Manager,
//! Microsoft Graph, Key Vault and Storage names and identities that a client learns about a
//! cloud from configuration.
//!
//! An Azure cloud is, to a client, a set of endpoints and identifiers. Each national cloud has its
//! own values for all of them ([Microsoft Entra national clouds]), and Resource Manager publishes
//! them at `GET /metadata/endpoints`. Azure Double holds two such sets in [`CloudProfile`]:
//!
//! - [`CloudProfile::public`], the public cloud's identities. The default setup serves them at
//!   each service's `https://localhost:<port>` address, so a client written for public Azure asks
//!   for the tokens and audiences it always asks for.
//! - [`CloudProfile::azure_double`], Azure Double's own cloud, modeled as a national cloud is: every
//!   name derives from one DNS suffix under `.localhost`, [`DEFAULT_SUFFIX`] unless the operator
//!   names another.
//!
//! The metadata endpoint, the printed `az cloud register` command, the audiences each service
//! accepts and the installation root's certificate names read their values from here, so they
//! can't disagree.
//!
//! ```
//! use azure_double_cloud::CloudProfile;
//!
//! let public = CloudProfile::public();
//! assert_eq!(public.resource_manager_audience(), "https://management.core.windows.net/");
//!
//! let own = CloudProfile::azure_double("azure-double.localhost").unwrap();
//! assert_eq!(public.key_vault_dns_suffix, None);
//! assert_eq!(own.key_vault_dns_suffix.as_deref(), Some("vault.azure-double.localhost"));
//! assert!(CloudProfile::azure_double("example.com").is_err());
//! ```
//!
//! [Microsoft Entra national clouds]: https://learn.microsoft.com/en-us/entra/identity-platform/authentication-national-cloud

use std::error::Error;
use std::fmt;

macro_rules! default_suffix {
    () => {
        "azure-double.localhost"
    };
}

/// The DNS suffix of Azure Double's own cloud unless the operator names another.
pub const DEFAULT_SUFFIX: &str = default_suffix!();

/// The wildcard name that covers every vault of Azure Double's own cloud under
/// [`DEFAULT_SUFFIX`], each at `<vault>.vault.azure-double.localhost`, as each public vault is at
/// `<vault>.vault.azure.net`.
pub const KEY_VAULT_WILDCARD: &str = concat!("*.vault.", default_suffix!());

/// The name under which Azure Double publishes its cloud metadata and the printed command
/// registers it with the Azure CLI, for the public profile.
///
/// Azure Double's own cloud takes its suffix as its name instead, so instances with different
/// suffixes register as different clouds. The Azure CLI treats metadata named `AzureCloud` as the public cloud and
/// replaces its sign-in authority with `https://login.microsoftonline.com`
/// (`_convert_arm_to_cli` in
/// <https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py>),
/// and refuses to register a second cloud under a built-in name, so the public profile served at
/// local addresses can't take the public cloud's name.
pub const CLOUD_NAME: &str = "AzureDouble";

/// Microsoft Graph's application ID, an audience Graph accepts in every cloud
/// (<https://learn.microsoft.com/en-us/graph/permissions-reference>).
const GRAPH_APP_ID: &str = "00000003-0000-0000-c000-000000000000";

/// Key Vault's application ID, an audience Key Vault accepts beside its URL audience
/// (<https://learn.microsoft.com/en-us/powershell/module/az.keyvault/add-azkeyvaultmanagedstorageaccount>).
const KEY_VAULT_APP_ID: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";

/// The Storage audience, "the same for all public and sovereign clouds"
/// (<https://learn.microsoft.com/azure/storage/blobs/authorize-access-azure-active-directory>).
const STORAGE_AUDIENCE: &str = "https://storage.azure.com/";

/// Which of the two clouds a [`CloudProfile`] describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The public cloud's identities.
    Public,
    /// Azure Double's own cloud, whose names derive from its DNS suffix.
    AzureDouble,
}

/// The endpoints and identities of one cloud.
///
/// Address fields name where a service listens: Azure Double's own cloud derives each from its
/// suffix, and the public profile leaves them `None`, because its services listen at the running
/// origins and never at a public host. Identity fields (issuers, audiences, resource and
/// application IDs) hold the values tokens and clients use in either profile. Host names carry no
/// scheme or port: a listener's port comes from its origin. Audiences and resource IDs are
/// written as the cloud publishes them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct CloudProfile {
    /// Which cloud this is.
    pub kind: Kind,
    /// The name the cloud metadata publishes and the Azure CLI registers: [`CLOUD_NAME`] for the
    /// public profile, and the suffix for Azure Double's own cloud.
    pub name: String,
    /// The DNS suffix of Azure Double's own names, such as `azure-double.localhost`, or `None`
    /// for the public cloud.
    pub suffix: Option<String>,
    /// The sign-in authority's host, or `None` when the authority is a running origin.
    pub authority_host: Option<String>,
    /// The v1.0 token issuer before the tenant ID: the issuer is this, the tenant, and `/`.
    pub v1_issuer_prefix: String,
    /// Resource Manager's host, or `None` when Resource Manager is a running origin.
    pub resource_manager_host: Option<String>,
    /// Resource Manager's token audiences as the cloud metadata publishes them, the one the Azure
    /// CLI asks for first.
    pub resource_manager_audiences: Vec<String>,
    /// Microsoft Graph's host, or `None` when Graph is a running origin.
    pub graph_host: Option<String>,
    /// Microsoft Graph's resource ID, with its final `/` as the Azure CLI writes it.
    pub graph_resource_id: String,
    /// Microsoft Graph's application ID audience.
    pub graph_app_id: &'static str,
    /// The DNS suffix a vault's name goes before, such as `vault.azure-double.localhost`, or
    /// `None` when the Key Vault origin decides vault addresses.
    pub key_vault_dns_suffix: Option<String>,
    /// Key Vault's URL audience.
    pub key_vault_audience: String,
    /// Key Vault's application ID audience.
    pub key_vault_app_id: &'static str,
    /// The DNS suffix a storage account's service host ends with, such as
    /// `core.azure-double.localhost`, or `None` when the Storage origin decides them.
    pub storage_dns_suffix: Option<String>,
    /// The Storage audience every cloud accepts. The per-account audience is the account's
    /// service URL under [`CloudProfile::storage_dns_suffix`].
    pub storage_audience: &'static str,
}

impl CloudProfile {
    /// The public cloud's identities, as the Azure CLI's built-in `AzureCloud` and Resource
    /// Manager's public metadata give them, with no addresses: its services are at the running
    /// origins.
    #[must_use]
    pub fn public() -> Self {
        Self {
            kind: Kind::Public,
            name: CLOUD_NAME.to_owned(),
            suffix: None,
            authority_host: None,
            v1_issuer_prefix: "https://sts.windows.net/".to_owned(),
            resource_manager_host: None,
            resource_manager_audiences: vec![
                "https://management.core.windows.net/".to_owned(),
                "https://management.azure.com/".to_owned(),
            ],
            graph_host: None,
            graph_resource_id: "https://graph.microsoft.com/".to_owned(),
            graph_app_id: GRAPH_APP_ID,
            key_vault_dns_suffix: None,
            key_vault_audience: "https://vault.azure.net".to_owned(),
            key_vault_app_id: KEY_VAULT_APP_ID,
            storage_dns_suffix: None,
            storage_audience: STORAGE_AUDIENCE,
        }
    }

    /// Azure Double's own cloud under `suffix`, with each service at `<service>.<suffix>`, as a
    /// national cloud's names derive from its domain.
    ///
    /// # Errors
    ///
    /// [`SuffixError`] when `suffix` isn't a lowercase DNS name that ends in `.localhost`, the
    /// only names the installation root can certify.
    pub fn azure_double(suffix: &str) -> Result<Self, SuffixError> {
        if !valid_suffix(suffix) {
            return Err(SuffixError {
                suffix: suffix.to_owned(),
            });
        }
        let name = |service: &str| Some(format!("{service}.{suffix}"));
        let url = |service: &str| format!("https://{service}.{suffix}");
        Ok(Self {
            kind: Kind::AzureDouble,
            name: suffix.to_owned(),
            suffix: Some(suffix.to_owned()),
            authority_host: name("login"),
            v1_issuer_prefix: url("sts") + "/",
            resource_manager_host: name("management"),
            resource_manager_audiences: vec![url("management") + "/"],
            graph_host: name("graph"),
            graph_resource_id: url("graph") + "/",
            graph_app_id: GRAPH_APP_ID,
            key_vault_dns_suffix: name("vault"),
            key_vault_audience: url("vault"),
            key_vault_app_id: KEY_VAULT_APP_ID,
            storage_dns_suffix: name("core"),
            storage_audience: STORAGE_AUDIENCE,
        })
    }

    /// The Resource Manager audience a client asks for: the first one the metadata publishes.
    #[must_use]
    pub fn resource_manager_audience(&self) -> &str {
        self.resource_manager_audiences
            .first()
            .map_or("", String::as_str)
    }

    /// The audiences Resource Manager accepts: each published one, with and without its final
    /// `/`, since the authority writes the resource into `aud` as the client sent it.
    #[must_use]
    pub fn accepted_resource_manager_audiences(&self) -> Vec<&str> {
        self.resource_manager_audiences
            .iter()
            .flat_map(|audience| [audience.as_str(), audience.trim_end_matches('/')])
            .collect()
    }

    /// The audiences Microsoft Graph accepts: its resource ID, with and without its final `/`, and
    /// its application ID.
    #[must_use]
    pub fn accepted_graph_audiences(&self) -> Vec<&str> {
        vec![
            &self.graph_resource_id,
            self.graph_resource_id.trim_end_matches('/'),
            self.graph_app_id,
        ]
    }

    /// The v1.0 token issuer for `tenant`.
    #[must_use]
    pub fn v1_issuer(&self, tenant: &str) -> String {
        format!("{}{tenant}/", self.v1_issuer_prefix)
    }
}

impl Default for CloudProfile {
    /// The public profile, which the default setup serves.
    fn default() -> Self {
        Self::public()
    }
}

/// A suffix for Azure Double's own cloud that isn't a lowercase DNS name ending in `.localhost`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuffixError {
    suffix: String,
}

impl fmt::Display for SuffixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the name suffix '{}' must be a lowercase DNS name that ends in .localhost, such as {DEFAULT_SUFFIX}",
            self.suffix
        )
    }
}

impl Error for SuffixError {}

/// Whether `suffix` is lowercase DNS labels, at least one, followed by `.localhost`.
fn valid_suffix(suffix: &str) -> bool {
    let Some(labels) = suffix.strip_suffix(".localhost") else {
        return false;
    };
    suffix.len() <= 253
        && labels.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::{CloudProfile, DEFAULT_SUFFIX, KEY_VAULT_WILDCARD};

    #[test]
    fn every_name_of_the_own_cloud_derives_from_its_suffix() {
        let own = CloudProfile::azure_double("contoso.localhost").expect("a valid suffix");
        assert_eq!(own.name, "contoso.localhost");
        assert_eq!(
            own.authority_host.as_deref(),
            Some("login.contoso.localhost")
        );
        assert_eq!(
            own.resource_manager_host.as_deref(),
            Some("management.contoso.localhost")
        );
        assert_eq!(
            own.resource_manager_audiences,
            ["https://management.contoso.localhost/"]
        );
        assert_eq!(own.graph_resource_id, "https://graph.contoso.localhost/");
        assert_eq!(
            own.key_vault_dns_suffix.as_deref(),
            Some("vault.contoso.localhost")
        );
        assert_eq!(
            own.storage_dns_suffix.as_deref(),
            Some("core.contoso.localhost")
        );
        assert_eq!(own.v1_issuer("t"), "https://sts.contoso.localhost/t/");
        let default = CloudProfile::azure_double(DEFAULT_SUFFIX).expect("the default suffix");
        assert_eq!(
            format!(
                "*.{}",
                default.key_vault_dns_suffix.expect("a vault suffix")
            ),
            KEY_VAULT_WILDCARD
        );
    }

    /// The public profile is identities only: its services' addresses are the running origins,
    /// so no address field holds a public host. Azure Double's own cloud derives each from its
    /// suffix.
    #[test]
    fn only_the_own_cloud_names_addresses() {
        let addresses = |profile: &CloudProfile| {
            [
                format!("{:?}", profile.authority_host),
                format!("{:?}", profile.resource_manager_host),
                format!("{:?}", profile.graph_host),
                format!("{:?}", profile.key_vault_dns_suffix),
                format!("{:?}", profile.storage_dns_suffix),
            ]
        };
        assert_eq!(addresses(&CloudProfile::public()), ["None"; 5]);
        let own = CloudProfile::azure_double("contoso.localhost").expect("a valid suffix");
        assert_eq!(
            addresses(&own),
            [
                r#"Some("login.contoso.localhost")"#,
                r#"Some("management.contoso.localhost")"#,
                r#"Some("graph.contoso.localhost")"#,
                r#"Some("vault.contoso.localhost")"#,
                r#"Some("core.contoso.localhost")"#,
            ]
        );
    }

    #[test]
    fn a_suffix_outside_localhost_or_with_invalid_labels_is_refused() {
        for suffix in [
            "localhost",
            ".localhost",
            "example.com",
            "azure-double.localhost.",
            "Azure-Double.localhost",
            "a..localhost",
            "-a.localhost",
            "a_b.localhost",
            "*.localhost",
        ] {
            assert!(CloudProfile::azure_double(suffix).is_err(), "{suffix}");
        }
    }

    #[test]
    fn each_accepted_audience_comes_with_and_without_its_final_slash() {
        let public = CloudProfile::public();
        assert_eq!(
            public.accepted_resource_manager_audiences(),
            [
                "https://management.core.windows.net/",
                "https://management.core.windows.net",
                "https://management.azure.com/",
                "https://management.azure.com",
            ]
        );
        assert_eq!(
            public.accepted_graph_audiences(),
            [
                "https://graph.microsoft.com/",
                "https://graph.microsoft.com",
                "00000003-0000-0000-c000-000000000000",
            ]
        );
    }
}
