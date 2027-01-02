//! The Resource Manager operations on the federated identity credentials of a user-assigned
//! identity, as the pinned specification of the identities defines them. An identity holds its
//! credentials, so deleting it removes them.
//!
//! The refusals and their messages are those that
//! [Microsoft's list of credential errors](https://github.com/MicrosoftDocs/entra-docs/blob/82598d9283407e54e3e7b8b96291863e3ee05dc2/docs/workload-id/workload-identity-federation-considerations.md#L175-L183)
//! gives. It gives no error codes, so the codes are Azure Double's own.

use std::sync::atomic::Ordering;

use azure_double_provider::http::StatusCode;
use azure_double_provider::namespaces::{
    invalid_content, is_properties, not_found, not_implemented, unserved,
};
use azure_double_provider::resources::decode;
use azure_double_provider::response::{error, json as answer};
use azure_double_provider::serde_json::{self, Value, json};
use azure_double_provider::{Access, Call, Host, Response, routes};
use azure_double_state::Precondition;

use super::{Identities, PAGE, TYPE, api_version, query};

routes! {
    /// Resource Manager requests for the federated identity credentials of an identity.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum CredentialRoute<'a> on ResourceManager {
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials", operation = "FederatedIdentityCredentials_List")]
        List { subscriptionId, resourceGroupName, resourceName } = "managed-identity-credential-list",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials/{federatedIdentityCredentialResourceName}", operation = "FederatedIdentityCredentials_Get")]
        Get { subscriptionId, resourceGroupName, resourceName, federatedIdentityCredentialResourceName } = "managed-identity-credential-get",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials/{federatedIdentityCredentialResourceName}", operation = "FederatedIdentityCredentials_CreateOrUpdate")]
        Put { subscriptionId, resourceGroupName, resourceName, federatedIdentityCredentialResourceName } = "managed-identity-credential-put",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{resourceName}/federatedIdentityCredentials/{federatedIdentityCredentialResourceName}", operation = "FederatedIdentityCredentials_Delete")]
        Delete { subscriptionId, resourceGroupName, resourceName, federatedIdentityCredentialResourceName } = "managed-identity-credential-delete",
    }
}

/// The versions the credential routes serve: only the pinned stable one.
const API_VERSIONS: [&str; 1] = ["2024-11-30"];

/// The checks Resource Manager runs before [`Identities::handle_credential`] answers `route`.
pub(crate) fn access(route: CredentialRoute<'_>) -> Access {
    let action = match route {
        CredentialRoute::List { .. } | CredentialRoute::Get { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials/read"
        }
        CredentialRoute::Put { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials/write"
        }
        CredentialRoute::Delete { .. } => {
            "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials/delete"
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
                    "Azure Double requires one api-version, {}, for {TYPE}/federatedIdentityCredentials.",
                    API_VERSIONS.join(" or ")
                ),
            )
        },
    }
}

#[derive(Clone, Debug)]
pub(super) struct Credential {
    name: String,
    issuer: String,
    subject: String,
    audiences: Vec<String>,
    /// The order of creation, which lists follow.
    sequence: u64,
}

impl Credential {
    fn is_named(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }

    /// The credential as the identity with resource ID `identity` returns it.
    fn document(&self, identity: &str) -> Value {
        json!({
            "id": format!("{identity}/federatedIdentityCredentials/{}", self.name),
            "name": self.name,
            "type": format!("{TYPE}/federatedIdentityCredentials"),
            "properties": {
                "issuer": self.issuer,
                "subject": self.subject,
                "audiences": self.audiences,
            },
        })
    }
}

/// What a `PUT` body asks for. An absent or empty property is empty here.
struct Settings {
    issuer: String,
    subject: String,
    audiences: Vec<String>,
}

impl Identities {
    /// Answers a request that passed the checks [`access`] declares.
    pub(crate) fn handle_credential(
        &self,
        call: &Call<'_>,
        route: CredentialRoute<'_>,
    ) -> Response {
        let param = |name| decode(call.param(name).unwrap_or_default());
        let id = format!(
            "/subscriptions/{}/resourceGroups/{}/providers/{TYPE}/{}",
            param("subscriptionId"),
            param("resourceGroupName"),
            param("resourceName")
        );
        let name = param("federatedIdentityCredentialResourceName");
        match route {
            CredentialRoute::List { .. } => self.list_credentials(call, &id),
            CredentialRoute::Get { .. } => self.get_credential(&id, &name),
            CredentialRoute::Put { .. } => self.put_credential(call.request.body(), &id, &name),
            CredentialRoute::Delete { .. } => self.delete_credential(&id, &name),
        }
    }

    pub(super) fn get_credential(&self, id: &str, name: &str) -> Response {
        let Some((identity, _)) = self.find(id) else {
            return no_identity();
        };
        match identity.credentials.iter().find(|held| held.is_named(name)) {
            Some(held) => answer(StatusCode::OK, &held.document(&identity.id)),
            None => not_found(&format!(
                "{TYPE}/{}/federatedIdentityCredentials/{name}",
                identity.name
            )),
        }
    }

    /// `FederatedIdentityCredentials_CreateOrUpdate`. The write replaces the identity only when no
    /// other request changed it, so two writes can't both take one issuer and subject.
    pub(super) fn put_credential(&self, body: &[u8], id: &str, name: &str) -> Response {
        let settings = match settings(body) {
            Ok(settings) => settings,
            Err(refused) => return refused,
        };
        if !is_name(name) {
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidResourceName",
                &format!("Federated Identity Credential name '{name}' is invalid."),
            );
        }
        let Some((mut identity, version)) = self.find(id) else {
            return no_identity();
        };
        let Settings {
            issuer,
            subject,
            audiences,
        } = settings;
        if issuer.is_empty() || subject.is_empty() || audiences.iter().any(String::is_empty) {
            return bad_request(
                "Federated Identity Credential from HTTP body has empty properties",
            );
        }
        if audiences.len() != 1 {
            return bad_request("Federated identity credentials must have exactly one audience.");
        }
        if identity
            .credentials
            .iter()
            .any(|held| !held.is_named(name) && held.issuer == issuer && held.subject == subject)
        {
            return bad_request(
                "Issuer and subject combination already exists for this Managed Identity.",
            );
        }
        let existing = identity
            .credentials
            .iter()
            .position(|held| held.is_named(name));
        let credential = Credential {
            name: existing.map_or_else(
                || name.to_owned(),
                |at| identity.credentials[at].name.clone(),
            ),
            issuer,
            subject,
            audiences,
            sequence: existing.map_or_else(
                || self.created.fetch_add(1, Ordering::Relaxed) + 1,
                |at| identity.credentials[at].sequence,
            ),
        };
        let document = credential.document(&identity.id);
        let status = if let Some(at) = existing {
            identity.credentials[at] = credential;
            StatusCode::OK
        } else {
            identity.credentials.push(credential);
            StatusCode::CREATED
        };
        let key = id.to_ascii_lowercase();
        if self
            .table
            .0
            .put(&key, identity, Precondition::Matches(version))
            .is_err()
        {
            return error(StatusCode::CONFLICT, "Conflict", "Conflict");
        }
        answer(status, &document)
    }

    /// `FederatedIdentityCredentials_Delete`: `200` when the credential existed, and `204` when
    /// not. A delete that loses to another write of the identity tries again.
    pub(super) fn delete_credential(&self, id: &str, name: &str) -> Response {
        let key = id.to_ascii_lowercase();
        loop {
            let Some((mut identity, version)) = self.find(id) else {
                return no_identity();
            };
            let held = identity.credentials.len();
            identity.credentials.retain(|held| !held.is_named(name));
            let status = if identity.credentials.len() == held {
                StatusCode::NO_CONTENT
            } else if self
                .table
                .0
                .put(&key, identity, Precondition::Matches(version))
                .is_ok()
            {
                StatusCode::OK
            } else {
                continue;
            };
            let mut response = Response::default();
            *response.status_mut() = status;
            return response;
        }
    }

    /// The identity's credentials in the order they were created, `$top` at a time and at most
    /// [`PAGE`]. The `$skiptoken` of a `nextLink` is the sequence number of the last credential of
    /// its page.
    fn list_credentials(&self, call: &Call<'_>, id: &str) -> Response {
        let top = query(call, "$top");
        let size = match top.as_deref().map(str::parse::<usize>) {
            None => PAGE,
            Some(Ok(top)) if top > 0 => top.min(PAGE),
            Some(_) => {
                return not_implemented(
                    "Azure Double doesn't implement a list with a $top that isn't a positive integer.",
                );
            }
        };
        let token = query(call, "$skiptoken");
        let Ok(after) = token.map_or(Ok(0), |token| token.parse::<u64>()) else {
            return not_implemented(
                "Azure Double doesn't implement a list with a $skiptoken that isn't a whole number.",
            );
        };
        let Some((identity, _)) = self.find(id) else {
            return no_identity();
        };
        let rest: Vec<&Credential> = identity
            .credentials
            .iter()
            .filter(|held| held.sequence > after)
            .collect();
        let page = &rest[..rest.len().min(size)];
        let mut body = json!({
            "value": page.iter().map(|held| held.document(&identity.id)).collect::<Vec<_>>(),
        });
        if let Some(last) = page.last()
            && rest.len() > size
        {
            let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
            let top = top.map_or_else(String::new, |top| format!("&$top={top}"));
            body["nextLink"] = format!(
                "{}{}?api-version={}{top}&$skiptoken={}",
                origin.trim_end_matches('/'),
                call.request.uri().path(),
                api_version(call),
                last.sequence
            )
            .into();
        }
        answer(StatusCode::OK, &body)
    }
}

/// The `404` for a request under an identity that doesn't exist.
fn no_identity() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "ResourceNotFound",
        "The parent user-assigned identity doesn't exist.",
    )
}

fn bad_request(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "BadRequest", message)
}

/// Whether `name` matches the pattern the pinned specification gives a credential's name,
/// `^[a-zA-Z0-9]{1}[a-zA-Z0-9-_]{2,119}$`.
fn is_name(name: &str) -> bool {
    (3..=120).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        && name.starts_with(|first: char| first.is_ascii_alphanumeric())
}

/// Reads the body of a `PUT`.
fn settings(body: &[u8]) -> Result<Settings, Response> {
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
    let text = |name: &str| match &properties[name] {
        Value::Null => Ok(String::new()),
        Value::String(text) => Ok(text.clone()),
        _ => Err(invalid_content(&format!("{name} must be a string."))),
    };
    let audiences = match &properties["audiences"] {
        // An absent list counts as one empty audience, which is an empty property.
        Value::Null => vec![String::new()],
        audiences => serde_json::from_value::<Vec<String>>(audiences.clone())
            .map_err(|_unreadable| invalid_content("audiences must be an array of strings."))?,
    };
    Ok(Settings {
        issuer: text("issuer")?,
        subject: text("subject")?,
        audiences,
    })
}
