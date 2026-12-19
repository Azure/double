//! Exercises Microsoft Graph's service principal reads with tokens from the instance's own
//! authority, sending the request paths that released clients send.
//!
//! [List servicePrincipals](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-list?view=graph-rest-1.0)
//! and [Get servicePrincipal](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0)
//! give the routes and say that a service principal can read its own details without any
//! application permission. Azure CLI 2.94.1 finds a service principal with
//! `$filter=servicePrincipalNames/any(c:c eq '<id>')`, percent-encoding the whole filter, and then
//! reads it by object id.

#[path = "support/authority.rs"]
#[expect(dead_code, reason = "these tests need only the request helpers")]
mod authority;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process and its commands"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use authority::{Answer, CertificateKey, form, parameter, random, send};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use instance::Instance;
use ring::digest;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
/// A client that holds Microsoft Graph's `Application.Read.All` application role.
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const CLIENT_URI: &str = "https://client.tenant.example";
/// A client that holds no Microsoft Graph application role.
const UNASSIGNED: &str = "88888888-8888-4888-8888-888888888888";
const UNASSIGNED_SP: &str = "99999999-9999-4999-8999-999999999999";
/// A service principal with a certificate in its `keyCredentials`.
const KEYED: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const KEYED_SP: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const KEY_ID: &str = "12121212-1212-4212-8212-121212121212";
const ABSENT: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
const USER: &str = "44444444-4444-4444-8444-444444444444";
const GRAPH: &str = "00000003-0000-0000-c000-000000000000";
const GRAPH_SP: &str = "55555555-5555-4555-8555-555555555555";
const APPLICATION_READ_ALL: &str = "9a5d68dd-52b0-4cc2-bd40-abcf44ac3a30";
const CALLBACK: &str = "http://127.0.0.1:5381/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

struct Server {
    instance: Instance,
    password: String,
    secret: String,
    unassigned_secret: String,
    certificate: String,
}

impl Server {
    fn start() -> Self {
        let server = Self {
            instance: Instance::start(BIN, &[]),
            password: random(),
            secret: random(),
            unassigned_secret: random(),
            certificate: STANDARD.encode(CertificateKey::generate().certificate),
        };
        let credential = |secret: &str| {
            json!([{"keyId":"66666666-6666-4666-8666-666666666666","secretText":secret,
                "startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}])
        };
        let document = json!({
            "organization":{"id":TENANT,"verifiedDomains":[{"name":"tenant.example"}]},
            "users":[{"id":USER,"accountEnabled":true,"userType":"Member",
                "displayName":"Synthetic Member","userPrincipalName":"member@tenant.example",
                "passwordProfile":{"password":server.password}}],
            "applications":[
                {"id":CLIENT,"appId":CLIENT,"web":{"redirectUris":[CALLBACK]},
                    "passwordCredentials":credential(&server.secret)},
                {"id":UNASSIGNED,"appId":UNASSIGNED,
                    "passwordCredentials":credential(&server.unassigned_secret)}],
            "servicePrincipals":[
                {"id":CLIENT_SP,"appId":CLIENT,"displayName":"Synthetic Client",
                    "servicePrincipalType":"Application","servicePrincipalNames":[CLIENT,CLIENT_URI]},
                {"id":UNASSIGNED_SP,"appId":UNASSIGNED,"displayName":"Unassigned Client",
                    "servicePrincipalNames":[UNASSIGNED]},
                {"id":KEYED_SP,"appId":KEYED,"displayName":"Keyed Service",
                    "servicePrincipalNames":[KEYED],
                    "customSecurityAttributes":{"Synthetic":{"Label":"fictional"}},
                    "keyCredentials":[{"keyId":KEY_ID,"type":"AsymmetricX509Cert",
                        "usage":"Verify","key":server.certificate}]},
                {"id":GRAPH_SP,"appId":GRAPH,"displayName":"Microsoft Graph",
                    "servicePrincipalNames":[GRAPH,"https://graph.microsoft.com"],
                    "appRoles":[{"id":APPLICATION_READ_ALL,"value":"Application.Read.All",
                        "isEnabled":true,"allowedMemberTypes":["Application"]}]}],
            "appRoleAssignments":[{"id":"graph-reader","principalId":CLIENT_SP,
                "resourceId":GRAPH_SP,"appRoleId":APPLICATION_READ_ALL}],
            "oauth2PermissionGrants":[{"id":"graph-consent","clientId":CLIENT_SP,
                "resourceId":GRAPH_SP,"consentType":"AllPrincipals","scope":"User.Read"}]
        });
        let imported = send(
            server.instance.endpoint("portal"),
            "POST",
            "/api/management/tenants",
            &json!({"document":document}).to_string(),
            &[],
        );
        assert_eq!(imported.status, 200, "{}", imported.body);
        server
    }

    fn app_token(&self, client: &str, secret: &str) -> String {
        let issued = send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", client),
                ("client_secret", secret),
                ("scope", "https://graph.microsoft.com/.default"),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    /// The token of the client that holds `Application.Read.All`.
    fn reader(&self) -> String {
        self.app_token(CLIENT, &self.secret)
    }

    /// The token of the client that holds no Microsoft Graph role.
    fn roleless(&self) -> String {
        self.app_token(UNASSIGNED, &self.unassigned_secret)
    }

    /// A delegated token for the member, signed in through the authorization-code flow.
    fn member_token(&self) -> String {
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
        let path = format!(
            "/{TENANT}/oauth2/v2.0/authorize?{}",
            form(&[
                ("client_id", CLIENT),
                ("redirect_uri", CALLBACK),
                ("response_type", "code"),
                ("scope", "https://graph.microsoft.com/User.Read"),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ])
        );
        let credentials = form(&[
            ("username", "member@tenant.example"),
            ("password", &self.password),
        ]);
        let authority = self.instance.endpoint("authority");
        let signed_in = send(authority, "POST", &path, &credentials, &[]);
        assert_eq!(signed_in.status, 302, "{}", signed_in.body);
        let code = parameter(signed_in.header("location").expect("callback"), "code");
        let redeemed = send(
            authority,
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", CLIENT),
                ("client_secret", &self.secret),
                ("redirect_uri", CALLBACK),
                ("code", &code),
                ("code_verifier", VERIFIER),
            ]),
            &[],
        );
        assert_eq!(redeemed.status, 200, "{}", redeemed.body);
        redeemed.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    /// Microsoft Graph's answer to `GET path`, sent as written, with `token` or no token.
    fn read(&self, path: &str, token: Option<&str>) -> Answer {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut headers = vec![("Accept", "application/json")];
        if let Some(value) = &bearer {
            headers.push(("Authorization", value));
        }
        send(self.instance.endpoint("graph"), "GET", path, "", &headers)
    }

    fn ok(&self, path: &str, token: &str) -> Value {
        let answer = self.read(path, Some(token));
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer.json()
    }

    fn fails(&self, path: &str, token: Option<&str>, status: u16, code: &str) {
        let answer = self.read(path, token);
        assert_eq!(answer.status, status, "{path}: {}", answer.body);
        assert_eq!(
            answer.json()["error"]["code"],
            code,
            "{path}: {}",
            answer.body
        );
    }

    /// Checks that Microsoft Graph refused a valid token that lacks the permission for `path`.
    fn denied(&self, path: &str, token: &str) {
        let answer = self.read(path, Some(token));
        assert_eq!(answer.status, 403, "{path}: {}", answer.body);
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "Authorization_RequestDenied", "{path}");
        assert_eq!(
            error["message"], "Insufficient privileges to complete the operation.",
            "{path}"
        );
        assert!(error["innerError"]["request-id"].is_string(), "{path}");
        assert!(error["innerError"]["date"].is_string(), "{path}");
    }
}

/// The filter that Azure CLI 2.94.1 sends for a service principal name, encoded as its
/// `quote(filter, safe='')` encodes it.
fn cli_filter(name: &str) -> String {
    let encoded: String = name
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!(
        "/v1.0/servicePrincipals?$filter=servicePrincipalNames%2Fany%28c%3Ac%20eq%20%27{encoded}%27%29"
    )
}

fn ids(page: &Value) -> Vec<&str> {
    page["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .map(|item| item["id"].as_str().expect("an id"))
        .collect()
}

/// The Azure CLI's lookup by service principal name finds the principal by its appId or by
/// another of its names, in a page whose context names the servicePrincipals collection.
#[test]
fn service_principal_name_filter_finds_the_principal() {
    let server = Server::start();
    let token = server.reader();
    let page = server.ok(&cli_filter(CLIENT), &token);
    assert_eq!(ids(&page), [CLIENT_SP]);
    assert!(
        page["@odata.context"]
            .as_str()
            .is_some_and(|context| context.ends_with("/v1.0/$metadata#servicePrincipals")),
        "{page}"
    );
    let found = &page["value"][0];
    assert_eq!(found["@odata.type"], "#microsoft.graph.servicePrincipal");
    assert_eq!(found["appId"], CLIENT);
    assert_eq!(found["displayName"], "Synthetic Client");
    assert_eq!(found["servicePrincipalType"], "Application");
    assert_eq!(found["servicePrincipalNames"], json!([CLIENT, CLIENT_URI]));

    assert_eq!(
        ids(&server.ok(&cli_filter(CLIENT_URI), &token)),
        [CLIENT_SP]
    );
    let plus =
        format!("/v1.0/servicePrincipals?$filter=servicePrincipalNames/any(x:x+eq+'{KEYED}')");
    assert_eq!(ids(&server.ok(&plus, &token)), [KEYED_SP]);
    assert_eq!(
        ids(&server.ok(&cli_filter(ABSENT), &token)),
        Vec::<&str>::new()
    );
}

/// `appId eq` finds the principal by its alternate key, and `or` joins two terms.
#[test]
fn app_id_filter_finds_the_principal() {
    let server = Server::start();
    let token = server.reader();
    let page = server.ok(
        &format!("/v1.0/servicePrincipals?$filter=appId%20eq%20%27{UNASSIGNED}%27"),
        &token,
    );
    assert_eq!(ids(&page), [UNASSIGNED_SP]);
    let either = format!(
        "/v1.0/servicePrincipals?$filter=appId eq '{KEYED}' or servicePrincipalNames/any(c:c eq '{CLIENT}')"
    )
    .replace(' ', "%20");
    assert_eq!(ids(&server.ok(&either, &token)), [CLIENT_SP, KEYED_SP]);
    let all = server.ok("/v1.0/servicePrincipals", &token);
    assert_eq!(ids(&all), [GRAPH_SP, CLIENT_SP, UNASSIGNED_SP, KEYED_SP]);
}

#[test]
fn service_principal_count_requires_eventual_consistency() {
    let server = Server::start();
    let token = server.reader();
    let path = "/v1.0/servicePrincipals?$count=true&$top=1";
    server.fails(path, Some(&token), 501, "NotImplemented");
    let bearer = format!("Bearer {token}");
    for (level, status) in [("strong", 501), ("eventual", 200)] {
        let answer = send(
            server.instance.endpoint("graph"),
            "GET",
            path,
            "",
            &[("Authorization", &bearer), ("ConsistencyLevel", level)],
        );
        assert_eq!(answer.status, status, "{}", answer.body);
        if status == 200 {
            let page = answer.json();
            assert_eq!(ids(&page).len(), 1);
            assert_eq!(page["@odata.count"], 4);
            assert!(page["@odata.nextLink"].is_string());
        }
    }
    let page = server.ok("/v1.0/servicePrincipals?$count=false", &token);
    assert!(page.get("@odata.count").is_none());
}

#[test]
fn service_principal_default_projection_omits_custom_security_attributes() {
    let server = Server::start();
    let token = server.reader();
    let page = server.ok(&cli_filter(KEYED), &token);
    let by_id = server.ok(&format!("/v1.0/servicePrincipals/{KEYED_SP}"), &token);
    let by_app = server.ok(&format!("/v1.0/servicePrincipals(appId='{KEYED}')"), &token);
    for found in [&page["value"][0], &by_id, &by_app] {
        assert_eq!(found["id"], KEYED_SP);
        assert!(found.get("customSecurityAttributes").is_none(), "{found}");
    }
}

#[test]
fn selecting_service_principal_custom_security_attributes_is_not_modeled() {
    let server = Server::start();
    let token = server.reader();
    for path in [
        format!("{}&$select=id,customSecurityAttributes", cli_filter(KEYED)),
        format!("/v1.0/servicePrincipals/{KEYED_SP}?$select=customSecurityAttributes"),
        format!("/v1.0/servicePrincipals(appId='{KEYED}')?$select=customSecurityAttributes"),
    ] {
        server.fails(&path, Some(&token), 501, "NotImplemented");
    }
}

/// A service principal reads by its object id and by `(appId='...')`, and a missing one is the
/// 404 `Request_ResourceNotFound` error.
#[test]
fn service_principal_reads_by_id_and_app_id() {
    let server = Server::start();
    let token = server.reader();
    for path in [
        format!("/v1.0/servicePrincipals/{KEYED_SP}"),
        format!("/v1.0/servicePrincipals(appId='{KEYED}')"),
        format!("/v1.0/servicePrincipals(appId=%27{KEYED}%27)"),
    ] {
        let found = server.ok(&path, &token);
        assert_eq!(found["id"], KEYED_SP, "{path}");
        assert_eq!(found["appId"], KEYED, "{path}");
        assert_eq!(found["@odata.type"], "#microsoft.graph.servicePrincipal");
    }
    let missing = server.read(&format!("/v1.0/servicePrincipals/{ABSENT}"), Some(&token));
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.json()["error"]["code"], "Request_ResourceNotFound");
    assert_eq!(
        missing.json()["error"]["message"],
        format!(
            "Resource '{ABSENT}' does not exist or one of its queried reference-property objects are not present."
        )
    );
    let missing_app = server.read(
        &format!("/v1.0/servicePrincipals(appId='{ABSENT}')"),
        Some(&token),
    );
    assert_eq!(missing_app.status, 404, "{}", missing_app.body);
    assert_eq!(
        missing_app.json()["error"]["code"],
        "Request_ResourceNotFound"
    );
    assert_eq!(
        missing_app.json()["error"]["message"],
        format!(
            "Resource '{ABSENT}' does not exist or one of its queried reference-property objects are not present."
        )
    );
}

/// A certificate's `key` comes back only when `$select` names `keyCredentials`, on a list as List
/// servicePrincipals documents with `$select=id,appId,keyCredentials`, and on a single read as Get
/// servicePrincipal documents. A list or a single read without that `$select` returns the key as
/// null. `$select` returns only the named properties and the id.
#[test]
fn certificate_keys_come_only_from_a_read_that_selects_them() {
    let server = Server::start();
    let token = server.reader();
    let listed = server.ok(&cli_filter(KEYED), &token);
    let read = server.ok(&format!("/v1.0/servicePrincipals/{KEYED_SP}"), &token);
    for found in [&listed["value"][0], &read] {
        assert_eq!(found["keyCredentials"][0]["keyId"], KEY_ID, "{found}");
        assert_eq!(found["keyCredentials"][0]["key"], Value::Null, "{found}");
    }

    let listed_selected = server.ok(
        &format!("{}&$select=id,appId,keyCredentials", cli_filter(KEYED)),
        &token,
    );
    let all_selected = server.ok("/v1.0/servicePrincipals?$select=keyCredentials", &token);
    let keyed_in_all = all_selected["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .find(|item| item["id"] == KEYED_SP)
        .expect("the keyed service principal");
    for found in [&listed_selected["value"][0], keyed_in_all] {
        assert_eq!(found["keyCredentials"][0]["keyId"], KEY_ID, "{found}");
        assert_eq!(
            found["keyCredentials"][0]["key"], server.certificate,
            "{found}"
        );
    }

    for path in [
        format!("/v1.0/servicePrincipals/{KEYED_SP}?$select=appId,keyCredentials"),
        format!("/v1.0/servicePrincipals(appId='{KEYED}')?$select=appId,keyCredentials"),
    ] {
        let selected = server.ok(&path, &token);
        assert_eq!(
            selected["keyCredentials"][0]["key"], server.certificate,
            "{path}"
        );
        let mut names: Vec<&str> = selected
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "@odata.context",
                "@odata.type",
                "appId",
                "id",
                "keyCredentials"
            ]
        );
    }

    let page = server.ok(
        &format!("/v1.0/servicePrincipals?$filter=appId%20eq%20%27{CLIENT}%27&$select=displayName"),
        &token,
    );
    assert_eq!(
        page["value"],
        json!([{"id":CLIENT_SP,"displayName":"Synthetic Client",
            "@odata.type":"#microsoft.graph.servicePrincipal"}])
    );
}

/// With `$select`, the context names the selected properties in parentheses, as the examples on
/// List servicePrincipals and Get servicePrincipal show, with `/$entity` after a single read's.
#[test]
fn select_names_the_selected_properties_in_the_context() {
    let server = Server::start();
    let token = server.reader();
    let context = |value: &Value| {
        value["@odata.context"]
            .as_str()
            .and_then(|context| context.split_once("/v1.0/"))
            .map(|(_, rest)| rest.to_owned())
    };
    let page = server.ok(
        &format!("{}&$select=id,displayName", cli_filter(CLIENT)),
        &token,
    );
    assert_eq!(
        context(&page).as_deref(),
        Some("$metadata#servicePrincipals(id,displayName)"),
        "{page}"
    );
    for path in [
        format!("/v1.0/servicePrincipals/{CLIENT_SP}?$select=appId,displayName"),
        format!("/v1.0/servicePrincipals(appId='{CLIENT}')?$select=appId,displayName"),
    ] {
        let read = server.ok(&path, &token);
        assert_eq!(
            context(&read).as_deref(),
            Some("$metadata#servicePrincipals(appId,displayName)/$entity"),
            "{path}: {read}"
        );
    }
    let page = server.ok(&cli_filter(CLIENT), &token);
    assert_eq!(
        context(&page).as_deref(),
        Some("$metadata#servicePrincipals"),
        "{page}"
    );
}

/// Filters and options that aren't modeled answer `501 NotImplemented`, and the service
/// principal filter fields stay off the user and group collections.
#[test]
fn unmodeled_service_principal_queries_are_not_implemented() {
    let server = Server::start();
    let token = server.reader();
    for path in [
        "/v1.0/servicePrincipals?$filter=startswith(displayName,%27Synthetic%27)".to_owned(),
        "/v1.0/servicePrincipals?$filter=displayName%20eq%20%27Synthetic%20Client%27".to_owned(),
        "/v1.0/servicePrincipals?$filter=servicePrincipalNames/any(c:c%20ne%20%27x%27)".to_owned(),
        "/v1.0/servicePrincipals?$filter=servicePrincipalNames/any(c:d%20eq%20%27x%27)".to_owned(),
        "/v1.0/servicePrincipals?$orderby=displayName".to_owned(),
        format!("/v1.0/servicePrincipals/{CLIENT_SP}?$expand=owners"),
        format!("/v1.0/servicePrincipals(appId={CLIENT})"),
        format!("/v1.0/users?$filter=appId%20eq%20%27{CLIENT}%27"),
        format!("/v1.0/groups?$filter=servicePrincipalNames/any(c:c%20eq%20%27{CLIENT}%27)"),
    ] {
        server.fails(&path, Some(&token), 501, "NotImplemented");
    }
}

/// A client without application roles reads its own service principal, by name, appId or id,
/// and nothing else: other supported reads return 403 `Authorization_RequestDenied`. Supported
/// `/me` reads and actions reject app-only tokens with 400 `BadRequest`.
#[test]
fn roleless_client_reads_only_its_own_service_principal() {
    let server = Server::start();
    let token = server.roleless();
    assert_eq!(
        ids(&server.ok(&cli_filter(UNASSIGNED), &token)),
        [UNASSIGNED_SP]
    );
    assert_eq!(
        ids(&server.ok(
            &format!("/v1.0/servicePrincipals?$filter=appId%20eq%20%27{UNASSIGNED}%27"),
            &token
        )),
        [UNASSIGNED_SP]
    );
    for path in [
        format!("/v1.0/servicePrincipals/{UNASSIGNED_SP}"),
        format!("/v1.0/servicePrincipals(appId='{UNASSIGNED}')"),
    ] {
        assert_eq!(server.ok(&path, &token)["id"], UNASSIGNED_SP);
    }
    for path in [
        cli_filter(CLIENT),
        cli_filter(ABSENT),
        "/v1.0/servicePrincipals".to_owned(),
        format!(
            "{}%20or%20appId%20eq%20%27{KEYED}%27&$top=1",
            cli_filter(UNASSIGNED)
        ),
        format!("/v1.0/servicePrincipals/{CLIENT_SP}"),
        format!("/v1.0/servicePrincipals/{ABSENT}"),
        format!("/v1.0/servicePrincipals(appId='{CLIENT}')"),
        format!("/v1.0/users/{USER}"),
    ] {
        server.denied(&path, &token);
    }
    let bearer = format!("Bearer {token}");
    let headers = [
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
        ("Authorization", bearer.as_str()),
    ];
    for (method, path, body) in [
        ("GET", "/v1.0/me", ""),
        ("GET", "/v1.0/me/memberOf", ""),
        ("POST", "/v1.0/me/checkMemberGroups", r#"{"groupIds":[]}"#),
        (
            "POST",
            "/v1.0/me/getMemberGroups",
            r#"{"securityEnabledOnly":false}"#,
        ),
    ] {
        let me = send(
            server.instance.endpoint("graph"),
            method,
            path,
            body,
            &headers,
        );
        assert_eq!(me.status, 400, "{method} {path}: {}", me.body);
        assert_eq!(me.json()["error"]["code"], "BadRequest");
        assert_eq!(
            me.json()["error"]["message"],
            "/me request is only valid with delegated authentication flow."
        );
    }
}

/// A signed-in member reads service principals, and a request without a token is refused.
#[test]
fn member_reads_service_principals_and_anonymous_callers_are_refused() {
    let server = Server::start();
    let token = server.member_token();
    assert_eq!(ids(&server.ok(&cli_filter(KEYED), &token)), [KEYED_SP]);
    assert_eq!(
        server.ok(&format!("/v1.0/servicePrincipals/{CLIENT_SP}"), &token)["appId"],
        CLIENT
    );
    for path in [
        cli_filter(CLIENT),
        format!("/v1.0/servicePrincipals/{CLIENT_SP}"),
    ] {
        server.fails(&path, None, 401, "InvalidAuthenticationToken");
    }
}
