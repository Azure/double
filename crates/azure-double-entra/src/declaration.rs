//! How the sign-in authority registers itself: it reads the tenant store and the service clock,
//! and offers its app-only token issuer to the providers that hand out managed identity tokens.

use std::sync::Arc;

use azure_double_directory::DIRECTORY;
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration, Handle};
use azure_double_provider::routes::RouteId;
use azure_double_provider::{
    Call, CommandGroup, Host, Manage, ManagementError, Operation, Provider, Reply, Response, Route,
    http,
};

use crate::{AppTokenIssuer, Entra};

/// The authority's app-only token issuer.
///
/// It signs with the keys the authority publishes at its `jwks_uri`, so a resource provider
/// validates a managed identity token like any other token from the authority. See
/// [`crate::issuance`].
pub const APP_TOKEN_ISSUER: Handle<Arc<dyn AppTokenIssuer>> =
    Handle::new("authority.app-token-issuer");

/// The name of the sign-in authority's service, the word a person gives `--service`.
pub const SERVICE: &str = "authority";

/// The authority's declaration: the service [`SERVICE`], which needs the tenant store and the
/// service clock, serves the sign-in authority listener, and offers [`APP_TOKEN_ISSUER`].
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        SERVICE,
        "The Microsoft Entra sign-in authority.",
        |handles| {
            let directory = handles.require(&DIRECTORY)?;
            let clock = handles.require(&CLOCK)?;
            let authority = Arc::new(Entra::with_clock(directory, clock));
            let issuer: Arc<dyn AppTokenIssuer> = Arc::<Entra>::clone(&authority);
            Ok(Built::new()
                .provider(Box::new(Shared(authority)))
                .offer(&APP_TOKEN_ISSUER, issuer))
        },
    )
    .listed("Microsoft Entra ID", Category::Identity)
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .offers(&APP_TOKEN_ISSUER)
    .hosts(&[Host::Authority])
}

/// The one authority the instance serves, shared with the issuer it offers, so tokens from either
/// carry a signature from the same key.
#[derive(Debug)]
struct Shared(Arc<Entra>);

impl Provider for Shared {
    fn routes(&self) -> Vec<Route> {
        self.0.routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        self.0.handle(call)
    }

    fn body_limit(&self, route: RouteId) -> usize {
        self.0.body_limit(route)
    }

    fn operation_body_limit(&self, operation: &str) -> usize {
        self.0.operation_body_limit(operation)
    }

    fn intercept(
        &self,
        host: Host,
        method: &http::Method,
        path: &str,
        headers: &http::HeaderMap,
    ) -> Option<Response> {
        self.0.intercept(host, method, path, headers)
    }

    fn delay(
        &self,
        host: Host,
        method: &http::Method,
        path: &str,
        headers: &http::HeaderMap,
    ) -> Option<std::time::Duration> {
        self.0.delay(host, method, path, headers)
    }

    fn serving(&self, hosts: &[Host]) {
        self.0.serving(hosts);
    }

    fn command_group(&self) -> Option<CommandGroup> {
        self.0.command_group()
    }

    fn management(&self) -> Vec<Operation> {
        self.0.management()
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        self.0.unversioned_operations()
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        self.0.manage(call)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use azure_double_ambient::ServiceClock;
    use azure_double_directory::{DIRECTORY, Directory};
    use azure_double_provider::cloud::CloudProfile;
    use azure_double_provider::registry::{CLOCK, Handles, Registry};
    use azure_double_provider::{Bytes, Call, Gate, Host, Origins, Request, http};
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use ring::signature;
    use serde_json::{Value, json};

    use super::{APP_TOKEN_ISSUER, declaration};
    use crate::AppTokenRequest;

    const AUTHORITY: &str = "https://login.local/";
    const TENANT: &str = "5e2f8a1c-7b3d-4c9e-8f0a-2d4b6c8e0f1a";
    const IDENTITY: &str = "6a7b8c9d-0e1f-4a2b-8c3d-4e5f6a7b8c9d";
    const IDENTITY_APP: &str = "7b8c9d0e-1f2a-4b3c-9d4e-5f6a7b8c9d0e";
    const VAULT: &str = "8c9d0e1f-2a3b-4c4d-8e5f-6a7b8c9d0e1f";

    /// A token from the offered issuer verifies with the key that the registered authority
    /// publishes at its `jwks_uri`, so both are the same authority.
    #[test]
    fn the_offered_issuer_signs_with_the_key_the_authority_publishes() {
        let directory = Arc::new(Directory::new());
        let document = json!({
            "organization": {"id": TENANT},
            "servicePrincipals": [
                {"id": IDENTITY, "appId": IDENTITY_APP, "servicePrincipalType": "ManagedIdentity"},
                {"id": VAULT, "appId": VAULT, "servicePrincipalNames": ["https://vault.local"]}
            ]
        });
        directory
            .import(document.as_object().expect("object"), None)
            .expect("tenant imports");
        let platform = Handles::new()
            .with(&DIRECTORY, directory)
            .with(&CLOCK, ServiceClock::new());
        let running = Registry::new(vec![declaration()])
            .start(&["authority"], platform)
            .expect("the authority starts");
        let issuer = running
            .handles()
            .get(&APP_TOKEN_ISSUER)
            .expect("the authority offers its issuer");
        let token = issuer
            .issue_app_token(&AppTokenRequest {
                authority: AUTHORITY,
                cloud: &CloudProfile::public(),
                tenant_id: TENANT,
                service_principal_id: IDENTITY,
                resource: "https://vault.local",
                now: 1_800_000_000,
            })
            .expect("a managed identity receives a token");

        let request: Request = http::Request::builder()
            .uri(format!("/{TENANT}/discovery/v2.0/keys"))
            .body(Bytes::new())
            .expect("request builds");
        let origins = Origins::new(vec![(Host::Authority, AUTHORITY.to_owned())]);
        let [authority] = running.providers() else {
            panic!("one provider runs");
        };
        let response = authority.handle(&Call::new(
            "keys",
            &[("tenant", TENANT.to_owned())],
            &request,
            &origins,
            &Gate::standard(),
        ));
        let keys: Value = serde_json::from_slice(response.body()).expect("JWKS");
        let parts: Vec<_> = token.access_token.split('.').collect();
        let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).expect("base64url");
        let header: Value = serde_json::from_slice(&decode(parts[0])).expect("header");
        let key = keys["keys"]
            .as_array()
            .expect("keys")
            .iter()
            .find(|key| key["kid"] == header["kid"])
            .expect("the authority publishes the token's key");
        signature::RsaPublicKeyComponents {
            n: decode(key["n"].as_str().expect("modulus")),
            e: decode(key["e"].as_str().expect("exponent")),
        }
        .verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            format!("{}.{}", parts[0], parts[1]).as_bytes(),
            &decode(parts[2]),
        )
        .expect("the signature verifies with the published key");
    }
}
