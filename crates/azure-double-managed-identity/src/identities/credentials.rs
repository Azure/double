//! The federated identity credentials of a user-assigned identity, as the pinned specification
//! `Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30` defines them.
//!
//! The statuses and messages of refused writes are those in
//! [Microsoft's table of errors](https://github.com/MicrosoftDocs/entra-docs/blob/816f3b739e8a3d4257d15afa7bafb414ba9a2590/docs/workload-id/workload-identity-federation-considerations.md#errors),
//! which gives no error codes. The answers to valid requests are those in
//! [this recording of Azure CLI](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/identity/tests/latest/recordings/test_federated_identity_credential.yaml).

use std::ops::Bound;

use azure_double_provider::http::uri::Scheme;
use azure_double_provider::http::{StatusCode, Uri};
use azure_double_provider::namespaces::{
    invalid_content, is_properties, not_found, not_implemented, unserved,
};
use azure_double_provider::resources::decode;
use azure_double_provider::response::{error, json as answer};
use azure_double_provider::serde_json::{self, Value, json};
use azure_double_provider::{Access, Call, Host, Response, routes};
use azure_double_state::Precondition;

use super::{Identities, Identity, api_version, empty, query};

/// The pinned stable version, the one that `az identity federated-credential` sends, and the one
/// that `az identity` sends for identities.
const API_VERSIONS: [&str; 3] = ["2024-11-30", "2025-01-31-preview", super::PREVIEW];
const TYPE: &str = "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials";
/// The most credentials Azure lets one identity have.
const LIMIT: usize = 20;
/// The most characters Azure lets an issuer, a subject or an audience have.
const LENGTH: usize = 600;

routes! {
    /// Resource Manager requests for the federated identity credentials of an identity.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum CredentialRoute<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials/{federatedIdentityCredentialResourceName}", operation = "FederatedIdentityCredentials_CreateOrUpdate")]
        Put { subscriptionId, resourceGroupName, resourceName, federatedIdentityCredentialResourceName } = "federated-credential-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials/{federatedIdentityCredentialResourceName}", operation = "FederatedIdentityCredentials_Get")]
        Get { subscriptionId, resourceGroupName, resourceName, federatedIdentityCredentialResourceName } = "federated-credential-get",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials/{federatedIdentityCredentialResourceName}", operation = "FederatedIdentityCredentials_Delete")]
        Delete { subscriptionId, resourceGroupName, resourceName, federatedIdentityCredentialResourceName } = "federated-credential-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials", operation = "FederatedIdentityCredentials_List")]
        List { subscriptionId, resourceGroupName, resourceName } = "federated-credential-list",
    }
}

/// The checks Resource Manager runs before [`Identities::handle_credential`] answers `route`.
pub(crate) fn access(route: CredentialRoute<'_>) -> Access {
    let action = match route {
        CredentialRoute::Put { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials/write"
        }
        CredentialRoute::Delete { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials/delete"
        }
        CredentialRoute::Get { .. } | CredentialRoute::List { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials/read"
        }
    };
    Access {
        action,
        api_versions: &API_VERSIONS,
        unsupported_version: |_| {
            error(
                StatusCode::BAD_REQUEST,
                "UnsupportedApiVersion",
                &format!(
                    "Azure Double requires one api-version, {}, for {TYPE}.",
                    API_VERSIONS.join(" or ")
                ),
            )
        },
    }
}

/// Which tokens of an outside issuer an identity accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Credential {
    name: String,
    issuer: String,
    subject: String,
    audience: String,
}

impl Credential {
    /// This credential of `identity` as Resource Manager returns it.
    fn document(&self, identity: &Identity) -> Value {
        json!({
            "id": format!("{}/federatedIdentityCredentials/{}", identity.id, self.name),
            "name": self.name,
            "type": TYPE,
            "properties": {
                "issuer": self.issuer,
                "subject": self.subject,
                "audiences": [self.audience],
            },
        })
    }
}

impl Identities {
    /// Answers a request that passed the checks [`access`] declares.
    pub(crate) fn handle_credential(
        &self,
        call: &Call<'_>,
        route: CredentialRoute<'_>,
    ) -> Response {
        let param = |name| decode(call.param(name).unwrap_or_default());
        let parent = format!(
            "/subscriptions/{}/resourceGroups/{}/providers/{}/{}",
            param("subscriptionId"),
            param("resourceGroupName"),
            super::TYPE,
            param("resourceName")
        );
        let name = param("federatedIdentityCredentialResourceName");
        match route {
            CredentialRoute::Put { .. } => match credential(call.request.body(), &name) {
                Ok(credential) => self.put_credential(&parent, &credential),
                Err(refused) => refused,
            },
            CredentialRoute::Get { .. } => {
                let Some((identity, _)) = self.find(&parent) else {
                    return no_parent();
                };
                match identity.credentials.get(&name.to_ascii_lowercase()) {
                    Some(credential) => answer(StatusCode::OK, &credential.document(&identity)),
                    None => not_found(&format!("{TYPE}/{}/{name}", identity.name)),
                }
            }
            CredentialRoute::Delete { .. } => self.delete_credential(&parent, &name),
            CredentialRoute::List { .. } => match self.find(&parent) {
                Some((identity, _)) => list(call, &identity),
                None => no_parent(),
            },
        }
    }

    /// `FederatedIdentityCredentials_CreateOrUpdate`. The identity holds its credentials, so the
    /// limit and the uniqueness of issuer and subject are checked against the version of the
    /// identity that the write replaces.
    fn put_credential(&self, parent: &str, credential: &Credential) -> Response {
        let key = credential.name.to_ascii_lowercase();
        self.change_credentials(parent, |identity| {
            let existing = identity.credentials.get(&key);
            if identity.credentials.iter().any(|(other, held)| {
                *other != key
                    && held.issuer == credential.issuer
                    && held.subject == credential.subject
            }) {
                return Err(bad_request(
                    "Issuer and subject combination already exists for this Managed Identity.",
                ));
            }
            if existing.is_none() && identity.credentials.len() == LIMIT {
                return Err(not_implemented(&format!(
                    "Azure lets an identity have at most {LIMIT} federated identity credentials, and doesn't document its answer to one more."
                )));
            }
            let (status, name) = existing.map_or(
                (StatusCode::CREATED, &credential.name),
                |existing| (StatusCode::OK, &existing.name),
            );
            let stored = Credential {
                name: name.clone(),
                ..credential.clone()
            };
            let response = answer(status, &stored.document(identity));
            identity.credentials.insert(key.clone(), stored);
            Ok(response)
        })
    }

    /// `FederatedIdentityCredentials_Delete`: `200` when the credential existed, and `204` when
    /// not.
    fn delete_credential(&self, parent: &str, name: &str) -> Response {
        let key = name.to_ascii_lowercase();
        self.change_credentials(parent, |identity| match identity.credentials.remove(&key) {
            Some(_) => Ok(empty(StatusCode::OK)),
            None => Err(empty(StatusCode::NO_CONTENT)),
        })
    }

    /// Stores what `change` makes of the credentials of the identity `parent` and returns its
    /// response, or stores nothing and returns the response it refuses with. A change that loses
    /// to another write of the identity tries again, unless that write changed the credentials:
    /// Azure answers concurrent writes of one identity's credentials with `409`.
    fn change_credentials(
        &self,
        parent: &str,
        change: impl Fn(&mut Identity) -> Result<Response, Response>,
    ) -> Response {
        let key = parent.to_ascii_lowercase();
        let mut before = None;
        loop {
            let Some((mut identity, version)) = self.find(parent) else {
                return no_parent();
            };
            let credentials = before.get_or_insert_with(|| identity.credentials.clone());
            if *credentials != identity.credentials {
                return concurrent(&identity.id);
            }
            let response = match change(&mut identity) {
                Ok(response) => response,
                Err(refused) => return refused,
            };
            if self
                .table
                .0
                .put(&key, identity, Precondition::Matches(version))
                .is_ok()
            {
                return response;
            }
        }
    }
}

/// `FederatedIdentityCredentials_List`: the credentials of `identity` in the order of their
/// names, `$top` at a time. The `$skiptoken` of a `nextLink` is the last name of its page.
fn list(call: &Call<'_>, identity: &Identity) -> Response {
    let top = match query(call, "$top").map(|top| top.parse::<usize>()) {
        None => LIMIT,
        Some(Ok(top)) if top > 0 => top,
        Some(_) => {
            return not_implemented(
                "Azure Double doesn't implement a list with a $top that isn't a positive integer.",
            );
        }
    };
    let after = query(call, "$skiptoken");
    if after.as_deref().is_some_and(|after| !is_name(after)) {
        return not_implemented(
            "Azure Double doesn't implement a list with a $skiptoken that it didn't return.",
        );
    }
    let start = after.as_deref().map_or(Bound::Unbounded, Bound::Excluded);
    let mut rest = identity
        .credentials
        .range::<str, _>((start, Bound::Unbounded));
    let page: Vec<_> = rest.by_ref().take(top).collect();
    let mut body = json!({
        "value": page
            .iter()
            .map(|(_, credential)| credential.document(identity))
            .collect::<Vec<_>>(),
    });
    if let Some((last, _)) = page.last()
        && rest.next().is_some()
    {
        let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
        body["nextLink"] = format!(
            "{}{}?api-version={}&$top={top}&$skiptoken={last}",
            origin.trim_end_matches('/'),
            call.request.uri().path(),
            api_version(call),
        )
        .into();
    }
    answer(StatusCode::OK, &body)
}

/// Reads the body of a `PUT` of the credential `name`.
fn credential(body: &[u8], name: &str) -> Result<Credential, Response> {
    if !is_name(name) {
        return Err(bad_request(&format!(
            "Federated Identity Credential name '{name}' is invalid."
        )));
    }
    let body: Value = serde_json::from_slice(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| invalid_content("The request body must be a JSON object."))?;
    let properties = &body["properties"];
    if !is_properties(properties) {
        return Err(invalid_content("properties must be an object."));
    }
    if let Some(refused) = unserved(
        "FederatedIdentityCredentials_CreateOrUpdate",
        properties,
        &[],
        &["issuer", "subject", "audiences"],
    ) {
        return Err(refused);
    }
    let text = |field: &str, value: &Value| match value {
        Value::Null => Err(empty_properties()),
        Value::String(text) if text.is_empty() => Err(empty_properties()),
        Value::String(text) if text.chars().count() > LENGTH || text.contains('*') => {
            Err(not_implemented(&format!(
                "Azure lets {field} have at most {LENGTH} characters and no wildcard, and doesn't document its answer to another value."
            )))
        }
        Value::String(text) => Ok(text.clone()),
        _ => Err(invalid_content(&format!("{field} must be a string."))),
    };
    let issuer = text("issuer", &properties["issuer"])?;
    if !is_https_url(&issuer) {
        return Err(not_implemented(
            "Azure Double implements only an issuer that is an absolute https URL with a host.",
        ));
    }
    let subject = text("subject", &properties["subject"])?;
    let audience = match &properties["audiences"] {
        Value::Null => return Err(empty_properties()),
        Value::Array(audiences) => match audiences.as_slice() {
            [audience] => text("an audience", audience)?,
            _ => {
                return Err(bad_request(
                    "Federated identity credentials must have exactly one audience.",
                ));
            }
        },
        _ => return Err(invalid_content("audiences must be an array.")),
    };
    Ok(Credential {
        name: name.to_owned(),
        issuer,
        subject,
        audience,
    })
}

/// Whether `issuer` is an absolute `https` URL with a host.
fn is_https_url(issuer: &str) -> bool {
    issuer.starts_with("https://")
        && issuer.parse::<Uri>().is_ok_and(|uri| {
            uri.scheme() == Some(&Scheme::HTTPS) && uri.host().is_some_and(|host| !host.is_empty())
        })
}

/// Whether `name` is 3 to 120 letters, digits, hyphens and underscores that start with a letter
/// or a digit, as Azure requires.
fn is_name(name: &str) -> bool {
    name.len() <= 120 && super::is_name(name)
}

/// A refusal whose status and message are Azure's. No published source gives the code.
fn bad_request(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "BadRequest", message)
}

fn empty_properties() -> Response {
    bad_request("Federated Identity Credential from HTTP body has empty properties")
}

/// The status and message are Azure's. No published source gives the code for a credential.
fn no_parent() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "ParentResourceNotFound",
        "The parent user-assigned identity doesn't exist.",
    )
}

/// The code and message are those in
/// [this report of a failed deployment](https://github.com/willvelida/mcp-afl-server/blob/aa4a4714c9a06d21b040abdfe2b79e156a6778db/docs/DEPLOYMENT.md).
fn concurrent(identity: &str) -> Response {
    error(
        StatusCode::CONFLICT,
        "ConcurrentFederatedIdentityCredentialsWritesForSingleManagedIdentity",
        &format!(
            "Too many Federated Identity Credentials are written concurrently for the managed identity '{identity}'. Concurrent Federated Identity Credentials writes under the same managed identity are not supported."
        ),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use azure_double_provider::resources::{Admission, Resources, Scopes};

    use super::super::{Change, Table};
    use super::*;

    const ID: &str = "/subscriptions/s/resourceGroups/g/providers/Microsoft.ManagedIdentity/userAssignedIdentities/builder";

    fn named(name: &str) -> Credential {
        Credential {
            name: name.to_owned(),
            issuer: "https://issuer.example".to_owned(),
            subject: name.to_owned(),
            audience: "api://AzureADTokenExchange".to_owned(),
        }
    }

    /// Changes the identity once, right after a request first reads it, as another write would.
    struct Racer {
        table: Arc<Table>,
        change: fn(&mut Identity),
        raced: AtomicBool,
    }

    impl Scopes for Racer {
        fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
            None
        }

        fn reachable(&self, id: &str, _: &Admission, _: &Resources) -> bool {
            if !self.raced.swap(true, Ordering::Relaxed) {
                let key = id.to_ascii_lowercase();
                let entry = self.table.0.get(&key).expect("the identity");
                let mut identity = (*entry.value).clone();
                (self.change)(&mut identity);
                self.table
                    .0
                    .put(&key, identity, Precondition::Matches(entry.version))
                    .expect("the other write");
            }
            true
        }
    }

    /// The identity `builder`, which `change` changes while the next request runs.
    fn raced(change: fn(&mut Identity)) -> Identities {
        let resources = Resources::default();
        let identities = Identities::new(resources.clone());
        let created = Change {
            location: Some("westus".to_owned()),
            tags: None,
        };
        let (written, _) = identities.store(
            ID,
            "builder",
            "tenant",
            &created,
            true,
            Admission::default(),
        );
        written.expect("a new identity");
        resources.govern(
            "racer",
            Arc::new(Racer {
                table: Arc::clone(&identities.table),
                change,
                raced: AtomicBool::new(false),
            }),
        );
        identities
    }

    #[test]
    fn an_issuer_is_an_https_url_with_a_host() {
        for issuer in [
            "https://issuer.example",
            "https://login.microsoftonline.com/tenant/v2.0",
            "https://issuer.example:8443/path?query",
        ] {
            assert!(is_https_url(issuer), "{issuer}");
        }
        for issuer in [
            "https://",
            "https:///path",
            "https://:443/path",
            "https:issuer.example",
            "HTTPS://issuer.example",
            "https://issuer example",
        ] {
            assert!(!is_https_url(issuer), "{issuer}");
        }
    }

    #[test]
    fn a_write_survives_a_concurrent_change_of_the_tags() {
        let identities = raced(|identity| identity.tags = json!({"team": "release"}));

        let response = identities.put_credential(ID, &named("main"));

        assert_eq!(response.status(), StatusCode::CREATED);
        let (identity, _) = identities.find(ID).expect("the identity");
        assert_eq!(identity.tags, json!({"team": "release"}));
        assert!(identity.credentials.contains_key("main"));
    }

    #[test]
    fn a_write_that_loses_to_another_credential_is_a_conflict() {
        let identities = raced(|identity| {
            identity
                .credentials
                .insert("other".to_owned(), named("other"));
        });

        let response = identities.put_credential(ID, &named("main"));

        assert_eq!(response.status(), StatusCode::CONFLICT);
        let (identity, _) = identities.find(ID).expect("the identity");
        assert_eq!(identity.credentials.keys().collect::<Vec<_>>(), ["other"]);
    }
}
