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
//! The metadata endpoint, the printed `az cloud register` command and the audiences Resource
//! Manager, Microsoft Graph and Key Vault accept read their values from here, so they can't
//! disagree. Azure Double's own names live under one DNS suffix, [`DEFAULT_SUFFIX`].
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

/// Microsoft Graph's application ID, an audience Graph accepts in every cloud
/// (<https://learn.microsoft.com/en-us/graph/permissions-reference>).
const GRAPH_APP_ID: &str = "00000003-0000-0000-c000-000000000000";

/// Key Vault's application ID, an audience Key Vault accepts beside its URL audience
/// (<https://learn.microsoft.com/en-us/powershell/module/az.keyvault/add-azkeyvaultmanagedstorageaccount>).
const KEY_VAULT_APP_ID: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";

/// The identities of one cloud.
///
/// They are the name it registers under, and the audiences and resource and application IDs that
/// tokens and clients use. Audiences and resource IDs are written as the
/// cloud publishes them. The profile holds no addresses: each service's address is its running
/// origin.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct CloudProfile {
    /// The name the cloud metadata publishes and the Azure CLI registers, [`CLOUD_NAME`].
    pub name: String,
    /// Resource Manager's token audiences as the cloud metadata publishes them, the one the Azure
    /// CLI asks for first.
    pub resource_manager_audiences: Vec<String>,
    /// Microsoft Graph's resource ID, with its final `/` as the Azure CLI writes it.
    pub graph_resource_id: String,
    /// Microsoft Graph's application ID audience.
    pub graph_app_id: &'static str,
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
            resource_manager_audiences: vec![
                "https://management.core.windows.net/".to_owned(),
                "https://management.azure.com/".to_owned(),
            ],
            graph_resource_id: "https://graph.microsoft.com/".to_owned(),
            graph_app_id: GRAPH_APP_ID,
            key_vault_app_id: KEY_VAULT_APP_ID,
        }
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
}

impl Default for CloudProfile {
    /// The public profile, which the default setup serves.
    fn default() -> Self {
        Self::public()
    }
}

#[cfg(test)]
mod tests {
    use super::CloudProfile;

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
