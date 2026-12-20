//! Checks that Key Vault reads the instance's one service clock, the clock every other provider
//! reads, so one `azure-double time` command moves token expiry in Key Vault and in Microsoft
//! Graph together.
//!
//! A resource server accepts an access token only while the current time falls between `nbf` and
//! `exp`, as the
//! [access tokens](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens)
//! page describes. The authority dates both tokens in service time.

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

use authority::{decode, form, random, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const CLIENT_SP: &str = "33333333-3333-4333-8333-333333333333";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const VAULT_SP: &str = "55555555-5555-4555-8555-555555555555";
const GRAPH: &str = "00000003-0000-0000-c000-000000000000";
const GRAPH_SP: &str = "66666666-6666-4666-8666-666666666666";
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
/// The instant both tokens are issued at, and its seconds since 1970.
const ISSUED: &str = "2030-01-02T03:04:05Z";
const ISSUED_SECONDS: u64 = 1_893_553_445;
/// The last second before both tokens' `exp`, and `exp` itself.
const LAST_VALID: &str = "2030-01-02T04:04:04Z";
const EXPIRED: &str = "2030-01-02T04:04:05Z";

/// An instance whose tenant has one application with a client secret, read access to Microsoft
/// Graph, and access to the vault, with the service clock stopped at [`ISSUED`].
struct Server {
    instance: Instance,
    secret: String,
}

impl Server {
    fn start() -> Self {
        let server = Self {
            instance: Instance::start(BIN, &[]),
            secret: random(),
        };
        let document = json!({
            "organization": {"id": TENANT, "displayName": "Synthetic Tenant"},
            "applications": [{"id": CLIENT, "appId": CLIENT, "passwordCredentials": [{
                "keyId": "77777777-7777-4777-8777-777777777777", "secretText": server.secret,
                "startDateTime": "2020-01-01T00:00:00Z", "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [
                {"id": CLIENT_SP, "appId": CLIENT},
                {"id": VAULT_SP, "appId": VAULT_APPLICATION},
                {"id": GRAPH_SP, "appId": GRAPH, "servicePrincipalNames":
                    [GRAPH, "https://graph.microsoft.com", "https://graph.microsoft.com/"],
                    "appRoles": [{"id": USER_READ_ALL, "value": "User.Read.All",
                        "isEnabled": true, "allowedMemberTypes": ["Application"]}]}],
            "appRoleAssignments": [{"id": "graph-reader", "principalId": CLIENT_SP,
                "resourceId": GRAPH_SP, "appRoleId": USER_READ_ALL}]
        });
        let portal = server.instance.endpoint("portal");
        let imported = send(
            portal,
            "POST",
            "/api/management/tenants",
            &json!({"document": document}).to_string(),
            &[],
        );
        assert_eq!(imported.status, 200, "{}", imported.body);
        let configured = send(
            portal,
            "PUT",
            "/api/management/key-vault/configuration",
            &json!({"document": {
                "tenant": TENANT,
                "authority": server.instance.endpoint("authority"),
                "grants": {CLIENT_SP: ["list"]}
            }})
            .to_string(),
            &[],
        );
        assert_eq!(configured.status, 200, "{}", configured.body);
        server.instance.run_json(&["time", "stop"]);
        server.set(ISSUED);
        server
    }

    /// Sets the service clock with one `azure-double time set` command.
    fn set(&self, instant: &str) {
        let shown = self
            .instance
            .run_json(&["time", "set", "--instant", instant]);
        assert_eq!(shown["mode"], "overriddenStopped", "{shown}");
    }

    /// An app-only token from the authority for `resource`.
    fn token(&self, resource: &str) -> String {
        let issued = send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &self.secret),
                ("scope", &format!("{resource}/.default")),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    /// The statuses Key Vault and Microsoft Graph answer for a list with these tokens.
    fn statuses(&self, vault: &str, graph: &str) -> (u16, u16) {
        let vault = send(
            self.instance.endpoint("keyVault"),
            "GET",
            "/secrets?api-version=7.5",
            "",
            &[("Authorization", &format!("Bearer {vault}"))],
        );
        let graph = send(
            self.instance.endpoint("graph"),
            "GET",
            "/v1.0/users",
            "",
            &[
                ("Accept", "application/json"),
                ("Authorization", &format!("Bearer {graph}")),
            ],
        );
        (vault.status, graph.status)
    }
}

/// The claims of a token, read without checking its signature.
fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("a JWS payload");
    serde_json::from_slice(&decode(payload)).expect("claims")
}

/// One `time set` moves both providers past `exp` together, and another moves both back.
#[test]
fn one_time_command_moves_key_vault_and_graph_token_expiry_together() {
    let server = Server::start();
    let vault = server.token(VAULT_APPLICATION);
    let graph = server.token("https://graph.microsoft.com");
    for token in [&vault, &graph] {
        let claims = claims(token);
        assert_eq!(claims["nbf"], ISSUED_SECONDS, "{claims}");
        assert_eq!(claims["exp"], ISSUED_SECONDS + 3600, "{claims}");
    }

    assert_eq!(server.statuses(&vault, &graph), (200, 200), "at {ISSUED}");
    server.set(EXPIRED);
    assert_eq!(server.statuses(&vault, &graph), (401, 401), "at {EXPIRED}");
    server.set(LAST_VALID);
    assert_eq!(
        server.statuses(&vault, &graph),
        (200, 200),
        "at {LAST_VALID}"
    );
}
