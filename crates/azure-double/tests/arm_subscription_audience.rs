//! Resource Manager's `Subscriptions_Get` accepts a token for the audience that the instance's
//! cloud metadata advertises, and for the local Resource Manager address, and refuses a token for
//! another local audience.
//!
//! `GET /metadata/endpoints` gives the cloud profile's audiences as `authentication.audiences`,
//! as Azure's own metadata gives its public ones, so a client registered with `az cloud register`
//! by discovery asks the authority for a token for the first of them, the audience the printed
//! command names too. Accepting the local address as well is Azure Double's rule, not a recorded
//! Azure answer.

#[path = "support/authority.rs"]
#[expect(dead_code, reason = "these tests need only the request helpers")]
mod authority;
#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process and its commands"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use authority::{Answer, decode, form, random, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const ARM_SP: &str = "88888888-8888-4888-8888-888888888888";
/// Azure Resource Manager's application ID.
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const OTHER_SP: &str = "99999999-9999-4999-8999-999999999999";
const OTHER_APP: &str = "44444444-4444-4444-8444-444444444444";
const FIRST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const VERSION: &str = "api-version=2022-12-01";

struct Server {
    instance: Instance,
    secret: String,
    /// The audience the cloud metadata advertises.
    advertised: String,
}

impl Server {
    /// Starts an instance, reads the advertised audience, and imports one tenant whose Resource
    /// Manager service principal names that audience in both forms, and whose other service
    /// principal names the local Microsoft Graph address.
    fn start() -> Self {
        let instance = Instance::start(BIN, &[]);
        let metadata = send(
            instance.endpoint("resourceManager"),
            "GET",
            "/metadata/endpoints?api-version=2022-09-01",
            "",
            &[],
        );
        assert_eq!(metadata.status, 200, "{}", metadata.body);
        let advertised = metadata.json()["authentication"]["audiences"][0]
            .as_str()
            .expect("an advertised audience")
            .to_owned();
        assert_eq!(advertised, "https://management.core.windows.net/");
        let server = Self {
            instance,
            secret: random(),
            advertised,
        };
        let graph = server.instance.endpoint("graph").to_owned();
        let tenant = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "applications": [{"id": CLIENT, "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": server.secret, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": CLIENT_SP, "appId": CLIENT},
                {"id": ARM_SP, "appId": ARM_APP, "servicePrincipalNames": [ARM_APP,
                    server.advertised, server.advertised.trim_end_matches('/'),
                    server.instance.endpoint("resourceManager"),
                    server.instance.endpoint("resourceManager").trim_end_matches('/')]},
                {"id": OTHER_SP, "appId": OTHER_APP, "servicePrincipalNames": [OTHER_APP,
                    graph.trim_end_matches('/')]}],
            "subscriptions": [{"subscriptionId": FIRST, "displayName": "First"}]
        });
        let imported = send(
            server.instance.endpoint("portal"),
            "POST",
            "/api/management/tenants",
            &json!({"document": tenant}).to_string(),
            &[],
        );
        assert_eq!(imported.status, 200, "{}", imported.body);
        server
    }

    /// A token for `scope` from the instance's authority, and its `aud` claim.
    fn token(&self, scope: &str) -> (String, String) {
        let issued = send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &self.secret),
                ("scope", scope),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{scope}: {}", issued.body);
        let token = issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned();
        let payload = token.split('.').nth(1).expect("a JWS payload");
        let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
        let audience = claims["aud"].as_str().expect("an aud claim").to_owned();
        (token, audience)
    }

    fn get(&self, token: &str) -> Answer {
        let bearer = format!("Bearer {token}");
        send(
            self.instance.endpoint("resourceManager"),
            "GET",
            &format!("/subscriptions/{FIRST}?{VERSION}"),
            "",
            &[("Accept", "application/json"), ("Authorization", &bearer)],
        )
    }
}

/// A token for the advertised audience, or for the local address, reads the subscription, whether
/// the token names it with its final `/` or without it.
#[test]
fn a_token_for_the_advertised_audience_reads_the_subscription() {
    let server = Server::start();
    let bare = server.advertised.trim_end_matches('/');
    let local = server.instance.endpoint("resourceManager").to_owned();
    let local_bare = local.trim_end_matches('/');
    for (scope, audience) in [
        (format!("{local_bare}/.default"), local_bare.to_owned()),
        (format!("{local}/.default"), local.clone()),
        (format!("{bare}/.default"), bare.to_owned()),
        (
            format!("{}/.default", server.advertised),
            server.advertised.clone(),
        ),
    ] {
        let (token, issued) = server.token(&scope);
        assert_eq!(issued, audience, "{scope}");
        let read = server.get(&token);
        assert_eq!(read.status, 200, "{scope}: {}", read.body);
        assert_eq!(read.json()["subscriptionId"], FIRST, "{}", read.body);
        assert_eq!(read.json()["tenantId"], TENANT, "{}", read.body);
    }
}

/// A token from the same authority for another local audience, the Microsoft Graph address, is
/// refused before any subscription is read.
#[test]
fn a_token_for_another_local_audience_is_refused() {
    let server = Server::start();
    let graph = server.instance.endpoint("graph").trim_end_matches('/');
    let (token, issued) = server.token(&format!("{graph}/.default"));
    assert_eq!(issued, graph);
    let refused = server.get(&token);
    assert_eq!(refused.status, 401, "{}", refused.body);
    assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        refused.json()["error"]["code"],
        "InvalidAuthenticationToken",
        "{}",
        refused.body
    );
    assert!(!refused.body.contains("First"), "{}", refused.body);
}
