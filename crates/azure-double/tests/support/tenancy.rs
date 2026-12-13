//! The three-tenant seed and client the multitenant authority tests share.
//!
//! The Microsoft identity platform's multitenant guide says the application object and its
//! credentials stay in the tenant that registered it, and that consent in another tenant creates a
//! service principal there, which holds that tenant's consent and app role assignments. Microsoft
//! Entra External ID's user properties page says a guest authenticates with its home organization,
//! so the guest object in the inviting tenant holds no credential.

use std::ops::Deref;

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::digest;
use serde_json::{Value, json};

use super::authority::{
    Answer, CertificateKey, Host, decode, form, keyed, no_tokens, random, send,
};

/// The tenant that registered the applications.
pub const REGISTRATION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
/// The users' tenant, which holds only the applications' service principals.
pub const HOME: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
/// A multitenant application (`AzureADMultipleOrgs`).
pub const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
/// A single-tenant application (`AzureADMyOrg`, the default audience).
pub const SINGLE: &str = "34343434-3434-4434-8434-343434343434";
/// The multitenant application's service principal in the users' tenant.
pub const HOME_CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
/// The member of the users' tenant.
pub const MEMBER: &str = "44444444-4444-4444-8444-444444444444";
/// The member's sign-in name, in the users' tenant's verified domain.
pub const MEMBER_NAME: &str = "member@contoso.example";
/// A guest's home tenant, which holds the guest's own account and its password.
pub const GUEST_HOME: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
/// The guest's account in its home tenant.
pub const GUEST_ACCOUNT: &str = "45454545-4545-4545-8545-454545454545";
/// The guest's sign-in name, in its home tenant's verified domain.
pub const GUEST_NAME: &str = "guest@fabrikam.example";
/// The guest object the users' tenant holds for that account, with no credential of its own.
pub const GUEST: &str = "46464646-4646-4646-8646-464646464646";
const RESOURCE: &str = "55555555-5555-4555-8555-555555555555";
const ROLE: &str = "56565656-5656-4656-8656-565656565656";
pub const CALLBACK: &str = "http://127.0.0.1:5381/callback?application=test";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

/// A running host with the registering tenant, the guest's home tenant and the users' tenant
/// imported.
pub struct Server {
    host: Host,
    /// The key of the certificate both applications register.
    pub key: CertificateKey,
    password: String,
}

impl Deref for Server {
    type Target = Host;
    fn deref(&self) -> &Host {
        &self.host
    }
}

impl Server {
    pub fn start() -> Self {
        let server = Self {
            host: Host::start(),
            key: CertificateKey::generate(),
            password: random(),
        };
        server.import(&server.registration());
        server.import(&server.guest_home());
        server.import(&server.home());
        server
    }

    /// The guest's home tenant: the guest's account with its password, the multitenant client's
    /// consent, and a guest object for the users' tenant's member whose annotation names a third
    /// tenant rather than the member's home.
    fn guest_home(&self) -> Value {
        json!({
            "organization":{"id":GUEST_HOME,
                "verifiedDomains":[{"name":"fabrikam.example","isDefault":true}]},
            "users":[
                {"id":GUEST_ACCOUNT,"accountEnabled":true,"userType":"Member",
                    "displayName":"Synthetic Guest","userPrincipalName":GUEST_NAME,
                    "passwordProfile":{"password":self.password}},
                {"id":"48484848-4848-4848-8848-484848484848","accountEnabled":true,
                    "userType":"Guest","displayName":"Synthetic Member",
                    "userPrincipalName":"member_contoso.example#EXT#@fabrikam.example",
                    "mail":MEMBER_NAME,"@azureDouble.homeTenantId":REGISTRATION}],
            "servicePrincipals":[
                {"id":"79797979-7979-4979-8979-797979797979","appId":CLIENT},
                {"id":"59595959-5959-4959-8959-595959595959","appId":RESOURCE,
                    "servicePrincipalNames":["api://synthetic"]}],
            "oauth2PermissionGrants":[{"id":"guest-home-consent",
                "clientId":"79797979-7979-4979-8979-797979797979",
                "resourceId":"59595959-5959-4959-8959-595959595959",
                "consentType":"AllPrincipals","scope":"read"}]
        })
    }

    /// The registering tenant: both application objects, with their certificate and redirect URI.
    fn registration(&self) -> Value {
        let application = |id: &str, app_id: &str, audience: &str| {
            json!({"id":id,"appId":app_id,"signInAudience":audience,
                "web":{"redirectUris":[CALLBACK]},
                "keyCredentials":[{"keyId":"12121212-1212-4212-8212-121212121212",
                    "type":"AsymmetricX509Cert","usage":"Verify",
                    "key":STANDARD.encode(&self.key.certificate)}]})
        };
        json!({
            "organization":{"id":REGISTRATION,
                "verifiedDomains":[{"name":"registration.example","isDefault":true}]},
            "applications":[
                application("81818181-8181-4181-8181-818181818181", CLIENT, "AzureADMultipleOrgs"),
                application("82828282-8282-4282-8282-828282828282", SINGLE, "AzureADMyOrg")],
            "servicePrincipals":[
                {"id":"91919191-9191-4191-8191-919191919191","appId":CLIENT},
                {"id":"92929292-9292-4292-8292-929292929292","appId":SINGLE},
                {"id":"93939393-9393-4393-8393-939393939393","appId":RESOURCE,
                    "servicePrincipalNames":["api://synthetic"]}]
        })
    }

    /// The users' tenant: a member, a guest whose credential lives in its home tenant, both
    /// clients' service principals with no application object, and the resource's app role,
    /// assignments and delegated consent.
    fn home(&self) -> Value {
        json!({
            "organization":{"id":HOME,"verifiedDomains":[{"name":"contoso.example","isDefault":true}]},
            "users":[
                {"id":MEMBER,"accountEnabled":true,"userType":"Member",
                    "displayName":"Synthetic Member","userPrincipalName":MEMBER_NAME,
                    "passwordProfile":{"password":self.password}},
                {"id":GUEST,"accountEnabled":true,"userType":"Guest",
                    "displayName":"Synthetic Guest",
                    "userPrincipalName":"guest_fabrikam.example#EXT#@contoso.example",
                    "mail":GUEST_NAME,"@azureDouble.homeTenantId":GUEST_HOME}],
            "servicePrincipals":[
                {"id":HOME_CLIENT_SP,"appId":CLIENT},
                {"id":"78787878-7878-4878-8878-787878787878","appId":SINGLE},
                {"id":"58585858-5858-4858-8858-585858585858","appId":RESOURCE,
                    "servicePrincipalNames":["api://synthetic"],
                    "appRoles":[{"id":ROLE,"value":"Data.Read.All","isEnabled":true,
                        "allowedMemberTypes":["Application"],"displayName":"Read data",
                        "description":"Read all data"}]}],
            "appRoleAssignments":[
                {"id":"client-role","principalId":HOME_CLIENT_SP,
                    "resourceId":"58585858-5858-4858-8858-585858585858","appRoleId":ROLE},
                {"id":"single-role","principalId":"78787878-7878-4878-8878-787878787878",
                    "resourceId":"58585858-5858-4858-8858-585858585858","appRoleId":ROLE}],
            "oauth2PermissionGrants":[{"id":"client-consent","clientId":HOME_CLIENT_SP,
                "resourceId":"58585858-5858-4858-8858-585858585858",
                "consentType":"AllPrincipals","scope":"read"}]
        })
    }

    /// Sends a token request at `tenant` authenticated with a PS256 assertion from `key`, which
    /// names that tenant's token endpoint as its audience, as MSAL.NET does for its authority.
    pub fn token(
        &self,
        tenant: &str,
        client: &str,
        key: &CertificateKey,
        fields: &[(&str, &str)],
    ) -> Answer {
        let assertion = key.assertion(
            client,
            &format!("{}{tenant}/oauth2/v2.0/token", self.authority),
        );
        let mut fields = fields.to_vec();
        fields.extend([
            ("client_id", client),
            (
                "client_assertion_type",
                "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
            ),
            ("client_assertion", &assertion),
        ]);
        send(
            &self.authority,
            "POST",
            &format!("/{tenant}/oauth2/v2.0/token"),
            &form(&fields),
            &[],
        )
    }

    pub fn application_token(&self, tenant: &str, client: &str, key: &CertificateKey) -> Answer {
        self.token(
            tenant,
            client,
            key,
            &[
                ("grant_type", "client_credentials"),
                ("scope", "api://synthetic/.default"),
            ],
        )
    }

    /// The claims of a token checked with the keys `tenant` publishes, which may be an alias's.
    pub fn claims(&self, tenant: &str, token: &Value) -> Value {
        self.verified(tenant, token).0
    }

    /// The claims of a token and the published key that verifies it.
    pub fn verified(&self, tenant: &str, token: &Value) -> (Value, Value) {
        let keys = send(
            &self.authority,
            "GET",
            &format!("/{tenant}/discovery/v2.0/keys"),
            "",
            &[],
        );
        assert_eq!(keys.status, 200, "{}", keys.body);
        keyed(token.as_str().expect("token"), &keys.json())
    }

    pub fn authorize(tenant: &str, client: &str, extra: &[(&str, &str)]) -> String {
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
        let mut fields = vec![
            ("client_id", client),
            ("redirect_uri", CALLBACK),
            ("response_type", "code"),
            ("scope", "openid offline_access api://synthetic/read"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", "synthetic-state"),
            ("nonce", "synthetic-nonce"),
        ];
        fields.extend_from_slice(extra);
        format!("/{tenant}/oauth2/v2.0/authorize?{}", form(&fields))
    }

    /// Signs the member in at `tenant` and returns the callback response.
    pub fn sign_in(&self, tenant: &str, client: &str, extra: &[(&str, &str)]) -> Answer {
        self.sign_in_as(tenant, client, extra, MEMBER_NAME, &self.password)
    }

    /// Signs `username` in to the multitenant client at `tenant` with the seed's password.
    pub fn sign_in_by_name(&self, tenant: &str, extra: &[(&str, &str)], username: &str) -> Answer {
        self.sign_in_as(tenant, CLIENT, extra, username, &self.password)
    }

    /// Opens the sign-in page at `tenant` and posts `username` and `password` to it.
    pub fn sign_in_as(
        &self,
        tenant: &str,
        client: &str,
        extra: &[(&str, &str)],
        username: &str,
        password: &str,
    ) -> Answer {
        let path = Self::authorize(tenant, client, extra);
        let page = send(&self.authority, "GET", &path, "", &[]);
        assert_eq!(page.status, 200, "{}", page.body);
        let body = form(&[("username", username), ("password", password)]);
        send(&self.authority, "POST", &path, &body, &[])
    }

    /// Redeems `code` at `tenant` with the registered certificate.
    pub fn redeem(&self, tenant: &str, code: &str, extra: &[(&str, &str)]) -> Answer {
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("redirect_uri", CALLBACK),
            ("code", code),
            ("code_verifier", VERIFIER),
        ];
        fields.extend_from_slice(extra);
        self.token(tenant, CLIENT, &self.key, &fields)
    }
}

/// The home account a `client_info` value names, as MSAL.NET's `ClientInfo` reads it.
pub fn account(client_info: &Value) -> Value {
    serde_json::from_slice(&decode(client_info.as_str().expect("client_info"))).expect("JSON")
}

/// The value of the hidden `form_post` field `name`.
pub fn posted(page: &str, name: &str) -> Option<String> {
    let marker = format!("name=\"{name}\" value=\"");
    let start = page.find(&marker)? + marker.len();
    Some(page[start..start + page[start..].find('"')?].to_owned())
}

/// The session cookie a sign-in response sets, as a `Cookie` header value.
pub fn session(signed_in: &Answer) -> String {
    signed_in
        .header("set-cookie")
        .expect("session cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned()
}

/// An application ID no tenant registers.
pub const UNKNOWN: &str = "68686868-6868-4868-8868-686868686868";

/// Checks the error code reference's AADSTS700016, "The application wasn't found in the
/// directory/tenant.", which Azure.Identity's troubleshooting guide shows released clients
/// reporting as `unauthorized_client`.
pub fn not_found(answer: &Answer) {
    assert_eq!(answer.status, 400, "{}", answer.body);
    let body = answer.json();
    assert_eq!(body["error"], "unauthorized_client", "{body}");
    assert_eq!(body["error_codes"], json!([700_016]), "{body}");
    let description = body["error_description"].as_str().expect("description");
    assert!(
        description.contains("The application wasn't found in the directory/tenant."),
        "{description}"
    );
    no_tokens(&body);
}
