//! The one definition of the cloud whose identities Azure Double serves: the name, audiences and
//! resource and application IDs that a client learns about a cloud from configuration.
//!
//! An Azure cloud is, to a client, a set of endpoints and identifiers. Each national cloud has its
//! own values for all of them ([Microsoft Entra national clouds]), and Resource Manager publishes
//! them at `GET /metadata/endpoints`. [`CloudProfile::public`] holds the public cloud's
//! identities, which the default setup serves at each service's local address, so a client
//! written for public Azure asks for the tokens and audiences it always asks for. Its addresses
//! are the running origins, never a public host.
//!
//! [`CloudProfile::azure_double`] gives Azure Double's own cloud, chosen with `--addressing
//! named`: every name and identity derives from one DNS suffix under `.localhost`
//! ([`DEFAULT_SUFFIX`] by default), as a national cloud's derive from its domain.
//!
//! The metadata endpoint, the printed `az cloud register` command and the audiences Resource
//! Manager, Microsoft Graph and Key Vault accept read their values from here, so they can't
//! disagree.
//!
//! ```
//! use azure_double_cloud::CloudProfile;
//!
//! let public = CloudProfile::public();
//! assert_eq!(public.resource_manager_audience(), "https://management.core.windows.net/");
//! assert_eq!(public.name, "AzureDouble");
//! ```
//!
//! [Microsoft Entra national clouds]: https://learn.microsoft.com/en-us/entra/identity-platform/authentication-national-cloud
//!
//! The crate also names `azure-double.localhost`, the suffix of Azure Double's own names, and the
//! wildcard vault name under it. Each vault at `<vault>.vault.<suffix>` challenges for
//! `vault.<suffix>`, and the installation leaf's Key Vault name reads the suffix too. `Origins`
//! carries the profile to every provider. `init` uses the selected profile's application ID and
//! audiences to seed Resource Manager's service principal. The cloud name rule of
//! [cargo xtask lint-content](https://github.com/Azure/double/blob/main/docs/xtask.md#cargo-xtask-lint-content)
//! reads the public cloud's hosts and application IDs from [`CloudProfile::public`]. The crate has
//! no dependencies.

use std::error::Error;
use std::fmt;

macro_rules! default_suffix {
    () => {
        "azure-double.localhost"
    };
}

/// The DNS suffix under which Azure Double names its own hosts, such as each vault's.
pub const DEFAULT_SUFFIX: &str = default_suffix!();

/// The wildcard name under [`DEFAULT_SUFFIX`] whose `*` the configured vault name replaces, giving
/// `<vault>.vault.azure-double.localhost`, as each public vault is at `<vault>.vault.azure.net`.
pub const KEY_VAULT_WILDCARD: &str = concat!("*.vault.", default_suffix!());

/// The name under which Azure Double publishes its cloud metadata and the printed command
/// registers it with the Azure CLI, for the public profile.
///
/// The Azure CLI treats metadata named `AzureCloud` as the public cloud and
/// replaces its sign-in authority with `https://login.microsoftonline.com`
/// (`_convert_arm_to_cli` in
/// <https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py>),
/// and refuses to register a second cloud under a built-in name, so the public profile served at
/// local addresses can't take the public cloud's name.
pub const CLOUD_NAME: &str = "AzureDouble";

/// The second name under which the cloud metadata list holds the cloud. It doesn't mean Azure
/// Double emulates Azure Stack Hub, and it doesn't make sign-in from a pipeline task supported.
///
/// The `AzureCLI@2` Azure Pipelines task runs
/// `az cloud set -n <environment of the service connection>`, and `AzureStack` is an environment
/// that a service connection can have. A cloud named `AzureCloud` can't serve,
/// since the Azure CLI replaces its sign-in authority, as [`CLOUD_NAME`] describes.
pub const PIPELINE_CLOUD_NAME: &str = "AzureStack";

/// The instance discovery host MSAL for Python 1.39.0 uses for an unknown authority.
///
/// MSAL sends instance discovery to this host, and names it in the alias lookup's authorization
/// endpoint, for an authority whose host isn't a Microsoft cloud's
/// (`_get_instance_discovery_host` in `msal/authority.py`). It is a client's fixed value, not one
/// of a cloud's identities, so it is the same under every profile.
pub const MSAL_DISCOVERY_HOST: &str = "login.microsoftonline.com";

/// Microsoft Graph's application ID, an audience Graph accepts in every cloud
/// (<https://learn.microsoft.com/en-us/graph/permissions-reference>).
const GRAPH_APP_ID: &str = "00000003-0000-0000-c000-000000000000";

/// Key Vault's application ID, an audience Key Vault accepts beside its URL audience
/// (<https://learn.microsoft.com/en-us/powershell/module/az.keyvault/add-azkeyvaultmanagedstorageaccount>).
const KEY_VAULT_APP_ID: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";

/// Resource Manager's application ID, the Windows Azure Service Management API's, an audience a
/// Resource Manager token may carry beside the URL audiences
/// (<https://learn.microsoft.com/en-us/azure/dev-box/how-to-configure-intune-conditional-access-policies>).
const RESOURCE_MANAGER_APP_ID: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";

/// The identities of one cloud, and the names Azure Double's own cloud serves at.
///
/// Identity fields are the name it registers under, and the audiences and resource and
/// application IDs that tokens and clients use, written as the cloud publishes them. Address
/// fields name where a service listens by default: Azure Double's own cloud derives each from its
/// suffix, and the public profile leaves them `None`, because its services listen at the running
/// origins and never at a public host. Host names carry no scheme or port: a listener's port
/// comes from its origin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct CloudProfile {
    /// The name the cloud metadata publishes and the Azure CLI registers: [`CLOUD_NAME`] for the
    /// public profile, and the suffix for Azure Double's own cloud, so instances under different
    /// suffixes register as different clouds.
    pub name: String,
    /// The DNS suffix of Azure Double's own cloud, such as `azure-double.localhost`, or `None`
    /// for the public profile.
    pub suffix: Option<String>,
    /// The sign-in authority's host, or `None` when the authority is a running origin.
    pub authority_host: Option<String>,
    /// Resource Manager's host, or `None` when Resource Manager is a running origin.
    pub resource_manager_host: Option<String>,
    /// Microsoft Graph's host, or `None` when Graph is a running origin.
    pub graph_host: Option<String>,
    /// The DNS suffix a vault's name goes before, such as `vault.azure-double.localhost`, or
    /// `None` when the Key Vault origin decides vault addresses.
    pub key_vault_dns_suffix: Option<String>,
    /// The security token service host that names a v1.0 token's issuer: `sts.windows.net` in
    /// the public cloud ([access token claims]) and `sts.<suffix>` in Azure Double's own cloud.
    /// It is a name in the token, not an address any client calls.
    ///
    /// [access token claims]: https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference
    pub v1_issuer_host: String,
    /// Resource Manager's token audiences as the cloud metadata publishes them, the one the Azure
    /// CLI asks for first.
    pub resource_manager_audiences: Vec<String>,
    /// Resource Manager's application ID audience.
    pub resource_manager_app_id: &'static str,
    /// Microsoft Graph's resource ID, with its final `/` as the Azure CLI writes it.
    pub graph_resource_id: String,
    /// Microsoft Graph's application ID audience.
    pub graph_app_id: &'static str,
    /// Key Vault's URL audience, which a client asks for without waiting for a vault's challenge:
    /// `https://vault.azure.net` in the public cloud, as Azure PowerShell's built-in environment
    /// names it ([`AzureEnvironmentConstants`]), and `https://vault.<suffix>` in Azure Double's own
    /// cloud.
    ///
    /// [`AzureEnvironmentConstants`]: https://github.com/Azure/azure-powershell-common/blob/653d8bf90f56c6a910a430c1bea457fcb1846b41/src/Authentication.Abstractions/AzureEnvironmentConstants.cs#L140
    pub key_vault_audience: String,
    /// Storage's audience, which a Storage account's challenge names as its resource:
    /// `https://storage.azure.com` in the public cloud.
    pub storage_audience: String,
    /// Key Vault's application ID audience.
    pub key_vault_app_id: &'static str,
}

impl CloudProfile {
    /// The public cloud's identities, as the Azure CLI's built-in `AzureCloud` and Resource
    /// Manager's public metadata give them.
    #[must_use]
    pub fn public() -> Self {
        Self {
            name: CLOUD_NAME.to_owned(),
            suffix: None,
            authority_host: None,
            resource_manager_host: None,
            graph_host: None,
            key_vault_dns_suffix: None,
            v1_issuer_host: "sts.windows.net".to_owned(),
            resource_manager_audiences: vec![
                "https://management.core.windows.net/".to_owned(),
                "https://management.azure.com/".to_owned(),
            ],
            resource_manager_app_id: RESOURCE_MANAGER_APP_ID,
            graph_resource_id: "https://graph.microsoft.com/".to_owned(),
            graph_app_id: GRAPH_APP_ID,
            key_vault_audience: "https://vault.azure.net".to_owned(),
            storage_audience: "https://storage.azure.com".to_owned(),
            key_vault_app_id: KEY_VAULT_APP_ID,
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
        let name = |service: &str| format!("{service}.{suffix}");
        Ok(Self {
            name: suffix.to_owned(),
            suffix: Some(suffix.to_owned()),
            authority_host: Some(name("login")),
            resource_manager_host: Some(name("management")),
            graph_host: Some(name("graph")),
            key_vault_dns_suffix: Some(name("vault")),
            v1_issuer_host: name("sts"),
            resource_manager_audiences: vec![format!("https://{}/", name("management"))],
            resource_manager_app_id: RESOURCE_MANAGER_APP_ID,
            graph_resource_id: format!("https://{}/", name("graph")),
            graph_app_id: GRAPH_APP_ID,
            key_vault_audience: format!("https://{}", name("vault")),
            storage_audience: format!("https://{}", name("storage")),
            key_vault_app_id: KEY_VAULT_APP_ID,
        })
    }

    /// The parent of every created vault's name: the Key Vault DNS suffix, `vault.<suffix>` under
    /// Azure Double's own cloud, and `vault.azure-double.localhost`, the default Key Vault wildcard
    /// name without its `*.` label, under the public profile, whose real suffix names Azure.
    #[must_use]
    pub fn vault_parent(&self) -> &str {
        self.key_vault_dns_suffix
            .as_deref()
            .unwrap_or_else(|| KEY_VAULT_WILDCARD.trim_start_matches("*."))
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

    /// The issuer of a v1.0 token for `tenant_id`, which the authority's v1.0 metadata publishes.
    #[must_use]
    pub fn v1_issuer(&self, tenant_id: &str) -> String {
        format!("https://{}/{tenant_id}/", self.v1_issuer_host)
    }

    /// The resource a delegated scope without a resource identifier names: Microsoft Graph's
    /// resource ID without its final `/`, as the scopes reference writes it
    /// (<https://learn.microsoft.com/en-us/entra/identity-platform/scopes-oidc>).
    #[must_use]
    pub fn default_scope_resource(&self) -> &str {
        self.graph_resource_id.trim_end_matches('/')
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

    /// The audiences every vault accepts, whatever its address: Key Vault's URL audience and its
    /// application ID. A vault also accepts the resource its challenge names, which comes from
    /// its address.
    #[must_use]
    pub fn accepted_key_vault_audiences(&self) -> [&str; 2] {
        [&self.key_vault_audience, self.key_vault_app_id]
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
    suffix.strip_suffix(".localhost").is_some()
        && !suffix.bytes().any(|byte| byte.is_ascii_uppercase())
        && dns_name(suffix)
}

/// Whether `name` is a DNS name by RFC 1123.
///
/// The name has at most 253 characters, in dot-separated labels of 1 to 63 ASCII letters,
/// digits, and hyphens that neither start nor end with a hyphen. Case and which names a caller
/// accepts are the caller's policy.
#[must_use]
pub fn dns_name(name: &str) -> bool {
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::{CloudProfile, DEFAULT_SUFFIX, KEY_VAULT_WILDCARD};

    /// The public profile is identities only: its services' addresses are the running origins,
    /// so no address field holds a public host. Azure Double's own cloud derives its name, each
    /// address and each identity from its suffix.
    #[test]
    fn every_name_of_the_own_cloud_derives_from_its_suffix() {
        let public = CloudProfile::public();
        assert_eq!(
            [
                &public.suffix,
                &public.authority_host,
                &public.resource_manager_host,
                &public.graph_host,
                &public.key_vault_dns_suffix,
            ],
            [&None; 5]
        );
        let own = CloudProfile::azure_double("contoso.localhost").expect("a valid suffix");
        assert_eq!(own.name, "contoso.localhost");
        assert_eq!(own.suffix.as_deref(), Some("contoso.localhost"));
        assert_eq!(
            own.authority_host.as_deref(),
            Some("login.contoso.localhost")
        );
        assert_eq!(
            own.resource_manager_host.as_deref(),
            Some("management.contoso.localhost")
        );
        assert_eq!(own.graph_host.as_deref(), Some("graph.contoso.localhost"));
        assert_eq!(
            own.resource_manager_audiences,
            ["https://management.contoso.localhost/"]
        );
        assert_eq!(own.graph_resource_id, "https://graph.contoso.localhost/");
        assert_eq!(
            own.accepted_key_vault_audiences(),
            [
                "https://vault.contoso.localhost",
                "cfa8b339-82a2-471a-a3c9-0fc0be7a4093"
            ]
        );
        assert_eq!(own.v1_issuer("t"), "https://sts.contoso.localhost/t/");
        assert_eq!(
            own.default_scope_resource(),
            "https://graph.contoso.localhost"
        );
        assert_eq!(public.v1_issuer("t"), "https://sts.windows.net/t/");
        assert_eq!(
            public.default_scope_resource(),
            "https://graph.microsoft.com"
        );
        let default = CloudProfile::azure_double(DEFAULT_SUFFIX).expect("the default suffix");
        assert_eq!(
            format!(
                "*.{}",
                default.key_vault_dns_suffix.expect("a vault suffix")
            ),
            KEY_VAULT_WILDCARD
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
