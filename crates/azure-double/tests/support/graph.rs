//! The synthetic tenant and token helpers the Microsoft Graph integration tests share.
//!
//! The base tenant holds one member, a confidential client that the tenant grants Microsoft
//! Graph's delegated `User.Read` for all users, a second client with no Microsoft Graph role, and
//! Microsoft Graph's service principal with no application roles. A test adds the applications,
//! roles, and cases only it needs before the tenant is imported, so each ID here means the same
//! thing in every test that uses it.
//!
//! The instance serves the public cloud unless a test starts it in another cloud, and the Microsoft
//! Graph service principal is named by that cloud's Graph resource ID.

use azure_double_provider::cloud::CloudProfile;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::digest;
use serde_json::{Value, json};

use super::authority::{Answer, form, parameter, random, send};
use super::instance::Instance;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
pub const TENANT: &str = "11111111-1111-4111-8111-111111111111";
/// The confidential client the member signs in with.
pub const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
pub const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
/// A second client that holds no Microsoft Graph application role.
pub const UNASSIGNED: &str = "88888888-8888-4888-8888-888888888888";
pub const UNASSIGNED_SP: &str = "99999999-9999-4999-8999-999999999999";
/// The member of the tenant.
pub const USER: &str = "44444444-4444-4444-8444-444444444444";
/// Microsoft Graph's application ID.
pub const GRAPH: &str = "00000003-0000-0000-c000-000000000000";
pub const GRAPH_SP: &str = "55555555-5555-4555-8555-555555555555";
const CALLBACK: &str = "http://127.0.0.1:5381/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// A running instance with the base tenant and what the test added to it.
pub struct Graph {
    pub instance: Instance,
    /// The member's password.
    pub password: String,
    /// The secret of `CLIENT`.
    pub secret: String,
    /// The secret of `UNASSIGNED`.
    pub unassigned_secret: String,
}

impl Graph {
    /// Starts an instance and imports the base tenant after `extend` changes its document.
    pub fn start(extend: impl FnOnce(&mut Value)) -> Self {
        Self::start_with_instance(|_, document| extend(document))
    }

    /// Starts an instance and imports the base tenant after `extend` uses its origins.
    pub fn start_with_instance(extend: impl FnOnce(&Instance, &mut Value)) -> Self {
        Self::start_in(&CloudProfile::public(), extend)
    }

    /// Starts an instance that serves `cloud`: the public cloud with the default addressing, and
    /// Azure Double's own cloud with `--addressing named` and its name suffix. It imports the
    /// base tenant after `extend` uses its origins.
    pub fn start_in(cloud: &CloudProfile, extend: impl FnOnce(&Instance, &mut Value)) -> Self {
        let addressing = match cloud.suffix.as_deref() {
            Some(suffix) => vec!["--addressing", "named", "--name-suffix", suffix],
            None => vec![],
        };
        let graph_names = cloud.accepted_graph_audiences();
        let graph = Self {
            instance: Instance::start(BIN, &addressing),
            password: random(),
            secret: random(),
            unassigned_secret: random(),
        };
        let credential = |secret: &str| {
            json!([{"keyId":"66666666-6666-4666-8666-666666666666","secretText":secret,
                "startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}])
        };
        let mut document = json!({
            "organization":{"id":TENANT,"verifiedDomains":[{"name":"tenant.example"}]},
            "users":[{"id":USER,"accountEnabled":true,"userType":"Member",
                "displayName":"Synthetic Member","userPrincipalName":"member@tenant.example",
                "passwordProfile":{"password":graph.password}}],
            "applications":[
                {"id":CLIENT,"appId":CLIENT,"web":{"redirectUris":[CALLBACK]},
                    "passwordCredentials":credential(&graph.secret)},
                {"id":UNASSIGNED,"appId":UNASSIGNED,
                    "passwordCredentials":credential(&graph.unassigned_secret)}],
            "servicePrincipals":[
                {"id":CLIENT_SP,"appId":CLIENT,"displayName":"Synthetic Client",
                    "servicePrincipalType":"Application","servicePrincipalNames":[CLIENT]},
                {"id":UNASSIGNED_SP,"appId":UNASSIGNED,"displayName":"Unassigned Client",
                    "servicePrincipalNames":[UNASSIGNED]},
                {"id":GRAPH_SP,"appId":GRAPH,"displayName":"Microsoft Graph",
                    "servicePrincipalNames":graph_names,
                    "appRoles":[]}],
            "appRoleAssignments":[],
            "oauth2PermissionGrants":[{"id":"graph-consent","clientId":CLIENT_SP,
                "resourceId":GRAPH_SP,"consentType":"AllPrincipals","scope":"User.Read"}]
        });
        extend(&graph.instance, &mut document);
        let imported = send(
            graph.instance.endpoint("portal"),
            "POST",
            "/api/management/tenants",
            &json!({"document":document}).to_string(),
            &[],
        );
        assert_eq!(imported.status, 200, "{}", imported.body);
        graph
    }

    /// An app-only token from `client` for the `.default` scope of the resource `resource` names.
    pub fn app_token(&self, client: &str, secret: &str, resource: &str) -> String {
        let issued = self.token(&[
            ("grant_type", "client_credentials"),
            ("client_id", client),
            ("client_secret", secret),
            ("scope", &format!("{resource}/.default")),
        ]);
        assert_eq!(issued.status, 200, "{}", issued.body);
        access_token(&issued)
    }

    /// Stops the instance's service clock at `instant`, written `YYYY-MM-DDTHH:MM:SSZ`.
    pub fn stop_clock_at(&self, instant: &str) {
        self.instance.run_json(&["time", "stop"]);
        self.instance
            .run_json(&["time", "set", "--instant", instant]);
    }

    /// Signs the member in to `CLIENT` for Microsoft Graph and returns the authorization code.
    pub fn sign_in(&self) -> String {
        self.sign_in_for("https://graph.microsoft.com/User.Read")
    }

    /// Signs the member in to `CLIENT` for the scopes `scope` and returns the authorization code.
    pub fn sign_in_for(&self, scope: &str) -> String {
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
        let path = format!(
            "/{TENANT}/oauth2/v2.0/authorize?{}",
            form(&[
                ("client_id", CLIENT),
                ("redirect_uri", CALLBACK),
                ("response_type", "code"),
                ("scope", scope),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ])
        );
        let credentials = form(&[
            ("username", "member@tenant.example"),
            ("password", &self.password),
        ]);
        let signed_in = send(
            self.instance.endpoint("authority"),
            "POST",
            &path,
            &credentials,
            &[],
        );
        assert_eq!(signed_in.status, 302, "{}", signed_in.body);
        parameter(signed_in.header("location").expect("callback"), "code")
    }

    /// The token endpoint's answer to redeeming the authorization code `code`.
    pub fn redeem(&self, code: &str) -> Answer {
        self.token(&[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT),
            ("client_secret", &self.secret),
            ("redirect_uri", CALLBACK),
            ("code", code),
            ("code_verifier", VERIFIER),
        ])
    }

    /// The token endpoint's answer to redeeming the refresh token `refresh_token` for `scope`.
    pub fn refresh(&self, refresh_token: &str, scope: &str) -> Answer {
        self.token(&[
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT),
            ("client_secret", &self.secret),
            ("refresh_token", refresh_token),
            ("scope", scope),
        ])
    }

    /// A delegated token for the member, signed in through the authorization-code flow.
    pub fn member_token(&self) -> String {
        let redeemed = self.redeem(&self.sign_in());
        assert_eq!(redeemed.status, 200, "{}", redeemed.body);
        access_token(&redeemed)
    }

    fn token(&self, fields: &[(&str, &str)]) -> Answer {
        send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(fields),
            &[],
        )
    }
}

fn access_token(answer: &Answer) -> String {
    answer.json()["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned()
}

/// Adds `item` to the `collection` array of the tenant document.
pub fn add(document: &mut Value, collection: &str, item: Value) {
    document[collection]
        .as_array_mut()
        .expect("a collection")
        .push(item);
}

/// The service principal whose object ID is `id`.
pub fn service_principal<'a>(document: &'a mut Value, id: &str) -> &'a mut Value {
    document["servicePrincipals"]
        .as_array_mut()
        .expect("service principals")
        .iter_mut()
        .find(|principal| principal["id"] == id)
        .expect("the service principal")
}

/// Gives Microsoft Graph the application role `value` with ID `role`, and assigns it to
/// `CLIENT`.
pub fn grant_graph_role(document: &mut Value, role: &str, value: &str) {
    service_principal(document, GRAPH_SP)["appRoles"]
        .as_array_mut()
        .expect("Microsoft Graph's application roles")
        .push(json!({"id":role,"value":value,"isEnabled":true,
            "allowedMemberTypes":["Application"]}));
    add(
        document,
        "appRoleAssignments",
        json!({"id":format!("graph-{value}"),"principalId":CLIENT_SP,"resourceId":GRAPH_SP,
            "appRoleId":role}),
    );
}
