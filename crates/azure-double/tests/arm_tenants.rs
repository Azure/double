//! Resource Manager's `Tenants_List`, through a running instance: a token from the instance's own
//! sign-in authority lists its own tenant, described from the tenant store, and a request without
//! a valid token or a supported `api-version` is refused before any tenant is read.
//!
//! The operation is `Tenants_List` from `Microsoft.Resources` api-version 2022-12-01, where
//! `TenantListResult` requires `value` and leaves `nextLink` optional, in
//! [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json).
//! It also answers api-version
//! [2021-01-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2021-01-01/subscriptions.json),
//! whose `TenantIdDescription` has the same properties, and
//! [2016-06-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2016-06-01/subscriptions.json),
//! whose `TenantIdDescription` has only `id` and `tenantId`. Azure PowerShell's Az.Accounts sends
//! those two versions. The refusals are the ones the subscription reads give.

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
/// A tenant whose organization holds only a name and a domain that isn't marked default.
const OTHER_TENANT: &str = "22222222-2222-4222-8222-222222222222";
const OTHER_CLIENT: &str = "55555555-5555-4555-8555-555555555555";
/// Azure Resource Manager's application ID.
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const VERSION: &str = "api-version=2022-12-01";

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
        let client = |id: &str, key: &str, principal: &str, resource_manager: &str| {
            json!({
                "applications": [{"id": id, "appId": id,
                    "passwordCredentials": [{"keyId": key, "secretText": server.secret,
                        "startDateTime": "2020-01-01T00:00:00Z",
                        "endDateTime": "2099-01-01T00:00:00Z"}]}],
                "servicePrincipals": [{"id": principal, "appId": id},
                    {"id": resource_manager, "appId": ARM_APP,
                        "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                            "https://management.azure.com"]}]
            })
        };
        let mut tenant = client(
            CLIENT,
            "66666666-6666-4666-8666-666666666666",
            "77777777-7777-4777-8777-777777777777",
            "88888888-8888-4888-8888-888888888888",
        );
        tenant["organization"] = json!({"id": TENANT, "displayName": "Contoso",
            "countryLetterCode": "US", "country": "United States", "tenantType": "AAD",
            "verifiedDomains": [{"name": "contoso.example", "isDefault": false},
                {"name": "contoso.test", "isDefault": true}]});
        tenant["subscriptions"] = json!([{"subscriptionId": "aaaaaaaa-0000-4000-8000-000000000001",
            "displayName": "First"}]);
        let mut other = client(
            OTHER_CLIENT,
            "99999999-9999-4999-8999-999999999999",
            "aaaaaaaa-1111-4111-8111-111111111111",
            "aaaaaaaa-2222-4222-8222-222222222222",
        );
        other["organization"] = json!({"id": OTHER_TENANT, "displayName": "Fabrikam",
            "verifiedDomains": [{"name": "fabrikam.example"}]});
        for document in [tenant, other] {
            let imported = send(
                server.instance.endpoint("portal"),
                "POST",
                "/api/management/tenants",
                &json!({"document": document}).to_string(),
                &[],
            );
            assert_eq!(imported.status, 200, "{}", imported.body);
        }
        server
    }

    /// A Resource Manager token for `client` in `tenant`, issued by the instance's authority.
    fn token_in(&self, tenant: &str, client: &str) -> String {
        let issued = send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{tenant}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", client),
                ("client_secret", &self.secret),
                ("scope", "https://management.azure.com/.default"),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    fn get(&self, path: &str, token: Option<&str>) -> Answer {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut headers = vec![("Accept", "application/json")];
        if let Some(bearer) = &bearer {
            headers.push(("Authorization", bearer));
        }
        send(
            self.instance.endpoint("resourceManager"),
            "GET",
            path,
            "",
            &headers,
        )
    }
}

/// The parameters of a `Bearer` challenge, sorted by name, since their order isn't asserted.
fn challenge(header: Option<&str>) -> Vec<(String, String)> {
    let header = header.expect("a WWW-Authenticate header");
    let (scheme, rest) = header.split_once(' ').expect("a scheme and parameters");
    assert_eq!(scheme, "Bearer", "{header}");
    let mut parameters = Vec::new();
    let mut rest = rest.trim_start();
    while !rest.is_empty() {
        let (name, value) = rest.split_once("=\"").expect("a quoted parameter");
        let (value, tail) = value.split_once('"').expect("a closing quote");
        parameters.push((name.trim().to_owned(), value.to_owned()));
        rest = tail.trim_start().trim_start_matches(',').trim_start();
    }
    parameters.sort();
    parameters
}

/// `Tenants_List` at 2022-12-01 and 2021-01-01 lists only the token's tenant, in the `Home`
/// category, with the organization's name, country, type and domains, and the default domain,
/// in one page with no `nextLink`.
// covers: arm Tenants_List
#[test]
fn a_token_lists_its_own_tenant() {
    let server = Server::start();
    let token = server.token_in(TENANT, CLIENT);

    for version in ["2022-12-01", "2021-01-01"] {
        let listed = server.get(&format!("/tenants?api-version={version}"), Some(&token));
        assert_eq!(listed.status, 200, "{version}: {}", listed.body);
        assert_eq!(
            listed.header("content-type"),
            Some("application/json; charset=utf-8")
        );
        assert_eq!(
            listed.json(),
            json!({"value": [{
                "id": format!("/tenants/{TENANT}"),
                "tenantId": TENANT,
                "tenantCategory": "Home",
                "displayName": "Contoso",
                "countryCode": "US",
                "country": "United States",
                "tenantType": "AAD",
                "domains": ["contoso.example", "contoso.test"],
                "defaultDomain": "contoso.test"
            }]}),
            "{version}"
        );
    }
}

/// A property the organization doesn't hold is left out, rather than given a value the store
/// doesn't have, and another tenant's token lists only that tenant.
#[test]
fn a_tenant_is_described_only_from_what_the_store_holds() {
    let server = Server::start();
    let token = server.token_in(OTHER_TENANT, OTHER_CLIENT);

    let listed = server.get(&format!("/tenants?{VERSION}"), Some(&token));
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(
        listed.json(),
        json!({"value": [{
            "id": format!("/tenants/{OTHER_TENANT}"),
            "tenantId": OTHER_TENANT,
            "tenantCategory": "Home",
            "displayName": "Fabrikam",
            "domains": ["fabrikam.example"]
        }]})
    );
}

/// At 2016-06-01, which Az.Accounts sends when Resource Manager refuses 2021-01-01, a tenant has
/// only `id` and `tenantId`, the two properties that version's `TenantIdDescription` defines.
#[test]
fn the_oldest_version_gives_only_the_ids() {
    let server = Server::start();
    let token = server.token_in(TENANT, CLIENT);

    let listed = server.get("/tenants?api-version=2016-06-01", Some(&token));
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(
        listed.json(),
        json!({"value": [{"id": format!("/tenants/{TENANT}"), "tenantId": TENANT}]})
    );
}

/// The list checks the api-version like the subscription reads: a missing one, another version
/// and a repeated one are refused at the gateway after the token check.
#[test]
fn the_list_needs_a_supported_api_version() {
    let server = Server::start();
    let token = server.token_in(TENANT, CLIENT);

    let missing = server.get("/tenants", Some(&token));
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_eq!(missing.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        missing.json(),
        json!({"error": {"code": "MissingApiVersionParameter",
            "message": "The api-version query parameter (?api-version=) is required for all requests."}})
    );

    for (query, sent) in [
        ("api-version=2020-01-01", "2020-01-01"),
        (
            "api-version=2022-12-01&api-version=2016-06-01",
            "2022-12-01,2016-06-01",
        ),
    ] {
        let refused = server.get(&format!("/tenants?{query}"), Some(&token));
        assert_eq!(refused.status, 400, "{query}: {}", refused.body);
        assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
        assert_eq!(
            refused.json(),
            json!({"error": {"code": "InvalidApiVersionParameter",
                "message": format!("The api-version '{sent}' is invalid. The supported versions are '2022-12-01,2021-01-01,2016-06-01'.")}}),
            "{query}"
        );
    }
}

/// A list without a token is refused with a challenge at the authority's `common` tenant, since
/// the request names no tenant, and so is a token that fails the check.
#[test]
fn a_list_without_a_valid_token_is_challenged_at_common() {
    let server = Server::start();
    let authority = server
        .instance
        .endpoint("authority")
        .trim_end_matches('/')
        .to_owned();

    let refused = server.get(&format!("/tenants?{VERSION}"), None);
    assert_eq!(refused.status, 401, "{}", refused.body);
    assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        challenge(refused.header("www-authenticate")),
        [
            (
                "authorization_uri".to_owned(),
                format!("{authority}/common")
            ),
            ("error".to_owned(), "invalid_token".to_owned()),
            (
                "error_description".to_owned(),
                "The authentication failed because of missing 'Authorization' header.".to_owned()
            ),
        ]
    );
    assert_eq!(
        refused.json(),
        json!({"error": {"code": "AuthenticationFailed",
            "message": "Authentication failed. The 'Authorization' header is missing."}})
    );

    let invalid = server.get(&format!("/tenants?{VERSION}"), Some("not-a-token"));
    assert_eq!(invalid.status, 401, "{}", invalid.body);
    assert_eq!(
        invalid.json(),
        json!({"error": {"code": "InvalidAuthenticationToken",
            "message": "The access token is invalid."}})
    );
    assert_eq!(
        challenge(invalid.header("www-authenticate"))[0],
        (
            "authorization_uri".to_owned(),
            format!("{authority}/common")
        )
    );
}

/// A token the instance issued is refused once the service clock is an hour past its `exp`,
/// with the subscription reads' expiry answer and a challenge at `common`.
#[test]
fn an_expired_token_is_challenged_at_common() {
    let server = Server::start();
    let token = server.token_in(TENANT, CLIENT);
    let payload = token.split('.').nth(1).expect("a JWS payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
    let exp = claims["exp"].as_i64().expect("an exp claim");
    server.instance.run_json(&["time", "stop"]);
    server
        .instance
        .run_json(&["time", "set", "--instant", instant(exp + 3600).as_str()]);

    let expired = server.get(&format!("/tenants?{VERSION}"), Some(&token));
    assert_eq!(expired.status, 401, "{}", expired.body);
    assert_eq!(expired.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        expired.json()["error"]["code"],
        "ExpiredAuthenticationToken",
        "{}",
        expired.body
    );
    assert_eq!(
        challenge(expired.header("www-authenticate")),
        [
            (
                "authorization_uri".to_owned(),
                format!(
                    "{}/common",
                    server.instance.endpoint("authority").trim_end_matches('/')
                )
            ),
            ("error".to_owned(), "invalid_token".to_owned()),
            (
                "error_description".to_owned(),
                "The access token has expired.".to_owned()
            ),
        ]
    );
}

/// Another method on the list's path gets `405`, since the path is a route.
#[test]
fn another_method_on_the_list_path_gets_405() {
    let server = Server::start();
    let refused = send(
        server.instance.endpoint("resourceManager"),
        "POST",
        &format!("/tenants?{VERSION}"),
        "",
        &[],
    );
    assert_eq!(refused.status, 405, "{}", refused.body);
}

/// A Unix time as an RFC 3339 UTC instant.
fn instant(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let of_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}
