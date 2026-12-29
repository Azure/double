//! Resource Manager's `Subscriptions_List`, `Subscriptions_Get` and `Subscriptions_ListLocations`,
//! through a running instance: subscriptions come from the tenant store, a token from the
//! instance's own sign-in authority lists and reads its tenant's, and a request without a valid
//! token is refused before any subscription is read.
//!
//! The operations come from `Microsoft.Resources` api-version 2022-12-01, the only version that
//! `Subscriptions_ListLocations` answers. `Subscriptions_List` and `Subscriptions_Get` have the
//! readme tag `package-subscriptions-2022-12`, where `SubscriptionListResult`
//! requires `value` and leaves `nextLink` optional, in
//! [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json).
//! The list and the read also answer api-versions
//! [2021-01-01](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2021-01-01/subscriptions.json),
//! whose `Subscription` has the same properties, and
//! [2016-06-01](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2016-06-01/subscriptions.json),
//! whose `Subscription` has no `tenantId`, `managedByTenants` or `tags`. Azure PowerShell's
//! Az.Accounts sends those two versions.
//! The not-found, missing-token and expired-token answers are the ones the locked acceptance
//! cases `subscription-not-found`, `arm-missing-token` and `arm-expired-token` of factory run
//! `arm-resource-groups-1` assert, and the read fields are the ones `tenant-two-subscriptions`
//! compares. The missing-api-version answer is the one in
//! [azure-sdk-for-go@afe50fd7](https://github.com/Azure/azure-sdk-for-go/blob/afe50fd72562cd72673e00aa90a9d191e67e3ab1/sdk/internal/recording/testdata/recordings/TestRecordingSanitizer/TestUriSubscriptionIdSanitizer.json).
//! The other-tenant code is the one
//! [Azure PowerShell@e267d09d](https://github.com/Azure/azure-powershell/blob/e267d09dc4707bcbed12401478a395d983503424/src/Accounts/Accounts/Models/RMProfileClient.cs)
//! reads from a subscription read with another tenant's token. Its status, message and challenge
//! are the ones in the response quoted in
//! [Microsoft Q&A 1055230](https://learn.microsoft.com/en-us/answers/questions/1055230/logic-app-run-issues),
//! which no Microsoft page or recording confirms.

use crate::support::authority;
use crate::support::instance;
use authority::{Answer, decode, form, random, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_TENANT: &str = "22222222-2222-4222-8222-222222222222";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const ARM_SP: &str = "88888888-8888-4888-8888-888888888888";
/// Azure Resource Manager's application ID.
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const FIRST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const SECOND: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const FOREIGN: &str = "bbbbbbbb-0000-4000-8000-000000000003";
/// A tenant with an application but no subscription.
const EMPTY_TENANT: &str = "44444444-4444-4444-8444-444444444444";
const EMPTY_CLIENT: &str = "55555555-5555-4555-8555-555555555555";
/// A subscription no tenant has.
const UNKNOWN: &str = "cccccccc-0000-4000-8000-000000000004";
const VERSION: &str = "api-version=2022-12-01";
/// The instant the expiry test stops the service clock at before a token is issued.
const ISSUED: &str = "2030-01-02T03:04:05Z";

/// Each subscription's policies differ, so a read can't return another subscription's.
fn policies(quota: &str, limit: &str) -> Value {
    json!({"locationPlacementId": "Internal_2014-09-01", "quotaId": quota, "spendingLimit": limit})
}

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
        let subscription = |id: &str, name: &str, policies: Value| json!({"subscriptionId": id, "displayName": name, "subscriptionPolicies": policies});
        let mut first = subscription(FIRST, "First", policies("Internal_2014-09-01", "Off"));
        first["tags"] = json!({"environment": "test"});
        first["managedByTenants"] = json!([{"tenantId": OTHER_TENANT}]);
        let tenant = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "applications": [{"id": CLIENT, "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": server.secret, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": CLIENT_SP, "appId": CLIENT},
                {"id": ARM_SP, "appId": ARM_APP, "servicePrincipalNames": [ARM_APP,
                    "https://management.azure.com/", "https://management.azure.com",
                    "https://management.core.windows.net/", "https://management.core.windows.net"]}],
            "subscriptions": [
                first,
                subscription(SECOND, "Second", policies("PayAsYouGo_2014-09-01", "On")),
            ]
        });
        let other = json!({
            "organization": {"id": OTHER_TENANT, "displayName": "Fabrikam",
                "verifiedDomains": [{"name": "fabrikam.example"}]},
            "subscriptions": [subscription(FOREIGN, "Foreign",
                policies("Sponsored_2016-01-01", "CurrentPeriodOff"))]
        });
        let empty = json!({
            "organization": {"id": EMPTY_TENANT, "displayName": "Northwind",
                "verifiedDomains": [{"name": "northwind.example"}]},
            "applications": [{"id": EMPTY_CLIENT, "appId": EMPTY_CLIENT,
                "passwordCredentials": [{"keyId": "99999999-9999-4999-8999-999999999999",
                    "secretText": server.secret, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": "aaaaaaaa-1111-4111-8111-111111111111", "appId": EMPTY_CLIENT},
                {"id": "aaaaaaaa-2222-4222-8222-222222222222", "appId": ARM_APP,
                    "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                        "https://management.azure.com"]}]
        });
        for document in [tenant, other, empty] {
            let imported = send(
                server.instance.endpoint("portal"),
                "POST",
                "/api/management/tenants",
                &json!({"document": document}).to_string(),
                &[],
            );
            assert_eq!(imported.status, 200, "{}", imported.body);
        }
        server.instance.run_json(&["time", "stop"]);
        server.set_time(ISSUED);
        server
    }

    /// A Resource Manager token for the client, issued by the instance's authority.
    fn token(&self) -> String {
        self.token_in(TENANT, CLIENT)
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

    fn set_time(&self, instant: &str) {
        self.instance
            .run_json(&["time", "set", "--instant", instant]);
    }

    /// The local authority origin a challenge names, without a trailing slash.
    fn authority(&self) -> &str {
        self.instance.endpoint("authority").trim_end_matches('/')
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

/// The days since 1970-01-01 as a proleptic Gregorian (year, month, day).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// A Unix time in the invariant `M/d/yyyy h:mm:ss tt` form the expiry message uses.
fn invariant(seconds: i64) -> String {
    let (year, month, day) = civil(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    let (hour, minute, second) = (of_day / 3600, of_day % 3600 / 60, of_day % 60);
    let (twelve, half) = match hour {
        0 => (12, "AM"),
        1..=11 => (hour, "AM"),
        12 => (12, "PM"),
        _ => (hour - 12, "PM"),
    };
    format!("{month}/{day}/{year} {twelve}:{minute:02}:{second:02} {half}")
}

/// A Unix time as an RFC 3339 UTC instant.
fn instant(seconds: i64) -> String {
    let (year, month, day) = civil(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

#[test]
fn the_time_forms_are_the_invariant_ones() {
    // 2030-01-02T03:04:05Z and the same time twelve and twenty-one hours later.
    assert_eq!(instant(1_893_553_445), ISSUED);
    assert_eq!(invariant(1_893_553_445), "1/2/2030 3:04:05 AM");
    assert_eq!(invariant(1_893_553_445 + 12 * 3600), "1/2/2030 3:04:05 PM");
    assert_eq!(invariant(1_893_553_445 + 21 * 3600), "1/3/2030 12:04:05 AM");
}

/// `Subscriptions_List` returns every subscription of the token's tenant, and none of another
/// tenant's, in one page with no `nextLink`.
// covers: arm Subscriptions_List
#[test]
fn a_token_lists_the_subscriptions_of_its_tenant() {
    let server = Server::start();
    let token = server.token();

    let listed = server.get(&format!("/subscriptions?{VERSION}"), Some(&token));
    assert_eq!(listed.status, 200, "{}", listed.body);
    let listed = listed.json();
    assert_eq!(
        listed.as_object().map(serde_json::Map::len),
        Some(1),
        "{listed}"
    );
    let mut ids: Vec<&str> = listed["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .map(|subscription| {
            assert_eq!(subscription["tenantId"], TENANT, "{subscription}");
            assert_eq!(subscription["state"], "Enabled", "{subscription}");
            subscription["subscriptionId"]
                .as_str()
                .expect("a subscriptionId")
        })
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, [FIRST, SECOND], "{listed}");
    let first = listed["value"]
        .as_array()
        .and_then(|value| {
            value
                .iter()
                .find(|subscription| subscription["subscriptionId"] == FIRST)
        })
        .expect("the first subscription");
    let read = server.get(&format!("/subscriptions/{FIRST}?{VERSION}"), Some(&token));
    assert_eq!(
        *first,
        read.json(),
        "a listed subscription is the one a read returns"
    );
}

/// A tenant with no subscription lists an empty `value`, which the Azure CLI's
/// `az login --allow-no-subscriptions` accepts.
#[test]
fn a_tenant_without_subscriptions_lists_none() {
    let server = Server::start();
    let token = server.token_in(EMPTY_TENANT, EMPTY_CLIENT);

    let listed = server.get(&format!("/subscriptions?{VERSION}"), Some(&token));
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(listed.json(), json!({"value": []}));
}

/// Another method on the list's path gets `405`, since the path is a route now.
#[test]
fn another_method_on_the_list_path_gets_405() {
    let server = Server::start();
    let refused = send(
        server.instance.endpoint("resourceManager"),
        "POST",
        &format!("/subscriptions?{VERSION}"),
        "",
        &[],
    );
    assert_eq!(refused.status, 405, "{}", refused.body);
}

/// A list without a token is refused with a challenge at the authority's `common` tenant, since
/// the request names no subscription and so no tenant.
#[test]
fn a_list_without_a_token_is_challenged_at_common() {
    let server = Server::start();

    let refused = server.get(&format!("/subscriptions?{VERSION}"), None);
    assert_eq!(refused.status, 401, "{}", refused.body);
    assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        challenge(refused.header("www-authenticate")),
        [
            (
                "authorization_uri".to_owned(),
                format!("{}/common", server.authority())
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
}

/// A list checks the api-version like a read: a missing one and another version are refused at
/// the gateway after the token check.
#[test]
fn a_list_needs_the_one_api_version() {
    let server = Server::start();
    let token = server.token();

    let missing = server.get("/subscriptions", Some(&token));
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_eq!(missing.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        missing.json()["error"]["code"],
        "MissingApiVersionParameter"
    );

    let other = server.get("/subscriptions?api-version=2020-01-01", Some(&token));
    assert_eq!(other.status, 400, "{}", other.body);
    assert_eq!(other.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        other.json(),
        json!({"error": {"code": "InvalidApiVersionParameter",
            "message": "The api-version '2020-01-01' is invalid. The supported versions are '2022-12-01,2021-01-01,2016-06-01'."}})
    );

    let repeated = server.get(
        &format!("/subscriptions?{VERSION}&api-version=2016-06-01"),
        Some(&token),
    );
    assert_eq!(repeated.status, 400, "{}", repeated.body);
    assert_eq!(
        repeated.json(),
        json!({"error": {"code": "InvalidApiVersionParameter",
            "message": "The api-version '2022-12-01,2016-06-01' is invalid. The supported versions are '2022-12-01,2021-01-01,2016-06-01'."}})
    );
}

/// The list and the read answer 2021-01-01, which Az.Accounts sends first, with every property
/// of the 2022-12-01 answer, and 2016-06-01, which it sends next, without the properties that
/// version's `Subscription` lacks: `tenantId`, `managedByTenants` and `tags`.
#[test]
fn each_supported_version_answers_in_its_own_shape() {
    let server = Server::start();
    let token = server.token();

    let full = server.get(&format!("/subscriptions/{FIRST}?{VERSION}"), Some(&token));
    assert_eq!(full.status, 200, "{}", full.body);
    let full = full.json();
    assert_eq!(full["tenantId"], TENANT, "{full}");
    assert_eq!(full["tags"], json!({"environment": "test"}), "{full}");
    assert_eq!(
        full["managedByTenants"],
        json!([{"tenantId": OTHER_TENANT}]),
        "{full}"
    );
    let mut older = full.clone();
    for property in ["tenantId", "managedByTenants", "tags"] {
        older.as_object_mut().expect("an object").remove(property);
    }

    for (version, expected) in [("2021-01-01", &full), ("2016-06-01", &older)] {
        let read = server.get(
            &format!("/subscriptions/{FIRST}?api-version={version}"),
            Some(&token),
        );
        assert_eq!(read.status, 200, "{version}: {}", read.body);
        assert_eq!(read.json(), *expected, "{version}");

        let listed = server.get(
            &format!("/subscriptions?api-version={version}"),
            Some(&token),
        );
        assert_eq!(listed.status, 200, "{version}: {}", listed.body);
        let listed = listed.json();
        assert_eq!(
            listed.as_object().map(serde_json::Map::len),
            Some(1),
            "{version}: {listed}"
        );
        let value = listed["value"].as_array().expect("a value array");
        assert_eq!(value.len(), 2, "{version}: {listed}");
        assert!(value.contains(expected), "{version}: {listed}");
        let second = value
            .iter()
            .find(|subscription| subscription["subscriptionId"] == SECOND)
            .expect("the second subscription");
        assert_eq!(
            second.get("tenantId").is_some(),
            version == "2021-01-01",
            "{version}: {second}"
        );
    }
}

/// A list with an expired token or a token that fails the check is refused like a read, with a
/// challenge at `common`.
#[test]
fn a_list_with_a_bad_token_is_challenged_at_common() {
    let server = Server::start();
    let token = server.token();
    let payload = token.split('.').nth(1).expect("a JWS payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
    let exp = claims["exp"].as_i64().expect("an exp claim");
    server.set_time(&instant(exp + 3600));

    for (sent, code) in [
        (token.as_str(), "ExpiredAuthenticationToken"),
        ("not-a-token", "InvalidAuthenticationToken"),
    ] {
        let refused = server.get(&format!("/subscriptions?{VERSION}"), Some(sent));
        assert_eq!(refused.status, 401, "{code}: {}", refused.body);
        assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
        assert_eq!(refused.json()["error"]["code"], code, "{}", refused.body);
        let challenge = challenge(refused.header("www-authenticate"));
        assert_eq!(
            challenge[0],
            (
                "authorization_uri".to_owned(),
                format!("{}/common", server.authority())
            ),
            "{code}"
        );
    }
}

/// `Subscriptions_Get` returns each of the token's tenant's subscriptions with the fields the
/// tenant store holds, under the property names the 2022-12-01 model gives them.
// covers: arm Subscriptions_Get
#[test]
fn a_token_reads_each_subscription_of_its_tenant() {
    let server = Server::start();
    let token = server.token();

    for (id, name, policies) in [
        (FIRST, "First", policies("Internal_2014-09-01", "Off")),
        (SECOND, "Second", policies("PayAsYouGo_2014-09-01", "On")),
    ] {
        let shown = server.get(&format!("/subscriptions/{id}?{VERSION}"), Some(&token));
        assert_eq!(shown.status, 200, "{id}: {}", shown.body);
        let shown = shown.json();
        assert_eq!(shown["id"], format!("/subscriptions/{id}"), "{shown}");
        assert_eq!(shown["subscriptionId"], id, "{shown}");
        assert_eq!(shown["displayName"], name, "{shown}");
        assert_eq!(shown["tenantId"], TENANT, "{shown}");
        assert_eq!(shown["state"], "Enabled", "{shown}");
        assert_eq!(shown["subscriptionPolicies"], policies, "{shown}");
    }
}

/// A subscription of another tenant is Azure's `InvalidAuthenticationTokenTenant`: the message
/// names the token's issuer, the issuer of the subscription's tenant and the authority to sign in
/// to, and the challenge names the subscription's tenant. Nothing of the subscription is shown.
#[test]
fn another_tenants_subscription_is_refused_with_its_tenants_authority() {
    let server = Server::start();
    let token = server.token();
    let payload = token.split('.').nth(1).expect("a JWS payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
    let issuer = claims["iss"].as_str().expect("an iss claim");
    assert!(issuer.contains(TENANT), "{issuer}");
    let expected = issuer.replace(TENANT, OTHER_TENANT);

    let foreign = server.get(&format!("/subscriptions/{FOREIGN}?{VERSION}"), Some(&token));
    assert_eq!(foreign.status, 401, "{}", foreign.body);
    assert_eq!(foreign.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        challenge(foreign.header("www-authenticate")),
        [
            (
                "authorization_uri".to_owned(),
                format!("{}/{OTHER_TENANT}", server.authority())
            ),
            ("error".to_owned(), "invalid_token".to_owned()),
            (
                "error_description".to_owned(),
                "The access token is from the wrong issuer. It must match the tenant associated \
                 with this subscription. Please use correct authority to get the token."
                    .to_owned()
            ),
        ]
    );
    assert_eq!(
        foreign.json(),
        json!({"error": {"code": "InvalidAuthenticationTokenTenant",
            "message": format!("The access token is from the wrong issuer '{issuer}'. It must \
                match the tenant '{expected}' associated with this subscription. Please use the \
                authority (URL) '{}/{OTHER_TENANT}' to get the token. Note, if the subscription is \
                transferred to another tenant there is no impact to the services, but information \
                about new tenant could take time to propagate (up to an hour). If you just \
                transferred your subscription and see this error message, please try back later.",
                server.authority())}})
    );
    for withheld in [
        "Foreign",
        "Sponsored_2016-01-01",
        "CurrentPeriodOff",
        "subscriptionPolicies",
    ] {
        assert!(
            !foreign.body.contains(withheld),
            "{withheld}: {}",
            foreign.body
        );
    }
}
/// A subscription no tenant has is the gateway's `SubscriptionNotFound`.
#[test]
fn an_unknown_subscription_is_not_found_at_the_gateway() {
    let server = Server::start();
    let token = server.token();

    let missing = server.get(&format!("/subscriptions/{UNKNOWN}?{VERSION}"), Some(&token));
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        missing.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(
        missing.json(),
        json!({"error": {"code": "SubscriptionNotFound",
            "message": format!("The subscription '{UNKNOWN}' could not be found.")}})
    );
}

/// An api-version the operation doesn't have is the gateway's `InvalidApiVersionParameter`, and
/// its message names the version. The supported-version list in the message isn't asserted.
#[test]
fn an_invalid_api_version_is_refused_at_the_gateway() {
    let server = Server::start();
    let token = server.token();

    let refused = server.get(
        &format!("/subscriptions/{FIRST}?api-version=1500-10-10"),
        Some(&token),
    );
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
    let error = &refused.json()["error"];
    assert_eq!(
        error["code"], "InvalidApiVersionParameter",
        "{}",
        refused.body
    );
    let message = error["message"].as_str().expect("a message");
    assert!(
        message
            .starts_with("The api-version '1500-10-10' is invalid. The supported versions are '")
            && message.ends_with("'."),
        "{message}"
    );
    assert!(!refused.body.contains("First"), "{}", refused.body);
}

/// A read without an api-version is the gateway's `MissingApiVersionParameter`.
#[test]
fn a_read_without_an_api_version_is_refused_at_the_gateway() {
    let server = Server::start();
    let token = server.token();

    let refused = server.get(&format!("/subscriptions/{FIRST}"), Some(&token));
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        refused.json(),
        json!({"error": {"code": "MissingApiVersionParameter",
            "message": "The api-version query parameter (?api-version=) is required for all requests."}})
    );
}

/// A repeated api-version is refused, and the message names every value the request sent,
/// joined with a comma. This answer is Azure Double's own rule.
#[test]
fn a_repeated_api_version_is_refused_with_the_values_sent() {
    let server = Server::start();
    let token = server.token();

    for (query, sent) in [
        (format!("{VERSION}&{VERSION}"), "2022-12-01,2022-12-01"),
        (
            format!("{VERSION}&api-version=2016-06-01"),
            "2022-12-01,2016-06-01",
        ),
        (format!("{VERSION}&api-version"), "2022-12-01,"),
        (format!("api-version&{VERSION}"), ",2022-12-01"),
    ] {
        let refused = server.get(&format!("/subscriptions/{FIRST}?{query}"), Some(&token));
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

/// A read without a token of a subscription no tenant has is refused with a challenge at the
/// authority's `common` tenant. The `common` challenge is Azure Double's own rule.
#[test]
fn an_unknown_subscription_without_a_token_is_challenged_at_common() {
    let server = Server::start();

    let refused = server.get(&format!("/subscriptions/{UNKNOWN}?{VERSION}"), None);
    assert_eq!(refused.status, 401, "{}", refused.body);
    assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        challenge(refused.header("www-authenticate")),
        [
            (
                "authorization_uri".to_owned(),
                format!("{}/common", server.authority())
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
}
/// A read without an `Authorization` header is refused with a challenge that names the
/// subscription's tenant at the instance's authority.
#[test]
fn a_read_without_a_token_is_refused_with_a_challenge() {
    let server = Server::start();

    let refused = server.get(&format!("/subscriptions/{FIRST}?{VERSION}"), None);
    assert_eq!(refused.status, 401, "{}", refused.body);
    assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        challenge(refused.header("www-authenticate")),
        [
            (
                "authorization_uri".to_owned(),
                format!("{}/{TENANT}", server.authority())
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
}

/// A token the instance issued is refused once the service clock is an hour past its `exp`, and
/// the message gives both times.
#[test]
fn an_expired_token_is_refused_with_both_times() {
    let server = Server::start();
    let token = server.token();

    let payload = token.split('.').nth(1).expect("a JWS payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
    assert_eq!(claims["aud"], "https://management.azure.com");
    let exp = claims["exp"].as_i64().expect("an exp claim");
    let now = exp + 3600;
    server.set_time(&instant(now));

    let expired = server.get(&format!("/subscriptions/{FIRST}?{VERSION}"), Some(&token));
    assert_eq!(expired.status, 401, "{}", expired.body);
    assert_eq!(expired.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        challenge(expired.header("www-authenticate")),
        [
            (
                "authorization_uri".to_owned(),
                format!("{}/{TENANT}", server.authority())
            ),
            ("error".to_owned(), "invalid_token".to_owned()),
            (
                "error_description".to_owned(),
                "The access token has expired.".to_owned()
            ),
        ]
    );
    assert_eq!(
        expired.json(),
        json!({"error": {"code": "ExpiredAuthenticationToken",
            "message": format!("The access token expiry UTC time '{}' is earlier than current UTC time '{}'.",
                invariant(exp), invariant(now))}})
    );
}

/// `Subscriptions_ListLocations` returns the public regions in one page, with paths under the
/// stored subscription, the paired region, and a zone mapping only for a region with zones.
// covers: arm Subscriptions_ListLocations
#[test]
fn a_token_lists_the_locations_of_a_subscription() {
    let server = Server::start();
    let token = server.token();

    let listed = server.get(
        &format!(
            "/subscriptions/{}/locations?{VERSION}",
            FIRST.to_uppercase()
        ),
        Some(&token),
    );
    assert_eq!(listed.status, 200, "{}", listed.body);
    let listed = listed.json();
    assert_eq!(
        listed.as_object().map(serde_json::Map::len),
        Some(1),
        "only `value`"
    );
    assert_eq!(
        *location(&listed, "eastus"),
        json!({
            "id": format!("/subscriptions/{FIRST}/locations/eastus"),
            "name": "eastus",
            "type": "Region",
            "displayName": "East US",
            "regionalDisplayName": "(US) East US",
            "metadata": {
                "geography": "United States",
                "geographyGroup": "US",
                "latitude": "37.3719",
                "longitude": "-79.8164",
                "physicalLocation": "Virginia",
                "regionCategory": "Recommended",
                "regionType": "Physical",
                "pairedRegion": [{"name": "westus",
                    "id": format!("/subscriptions/{FIRST}/locations/westus")}]
            },
            "availabilityZoneMappings": [
                {"logicalZone": "1", "physicalZone": "eastus-az2"},
                {"logicalZone": "2", "physicalZone": "eastus-az3"},
                {"logicalZone": "3", "physicalZone": "eastus-az1"}
            ]
        })
    );
    let west = location(&listed, "westus");
    assert_eq!(west.get("availabilityZoneMappings"), None, "{west}");

    let second = server.get(
        &format!("/subscriptions/{SECOND}/locations?{VERSION}"),
        Some(&token),
    );
    assert_eq!(
        location(&second.json(), "eastus")["availabilityZoneMappings"],
        json!([
            {"logicalZone": "1", "physicalZone": "eastus-az3"},
            {"logicalZone": "2", "physicalZone": "eastus-az1"},
            {"logicalZone": "3", "physicalZone": "eastus-az2"}
        ]),
        "another subscription can number the zones in another order"
    );

    let names: Vec<&str> = listed["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|region| region["name"].as_str())
        .collect();
    assert!(names.contains(&"southeastasia3"), "{names:?}");
    assert!(!names.contains(&"saudiarabiaeast"), "{names:?}");
    for unpaired in ["swedencentral", "taiwannorth"] {
        assert_eq!(
            location(&listed, unpaired)["metadata"]["pairedRegion"],
            json!([]),
            "{unpaired}"
        );
    }

    for flag in ["true", "false"] {
        let extended = server.get(
            &format!("/subscriptions/{FIRST}/locations?{VERSION}&includeExtendedLocations={flag}"),
            Some(&token),
        );
        assert_eq!(extended.status, 200, "{flag}: {}", extended.body);
        assert_eq!(extended.json(), listed, "{flag}");
    }
}

/// The entry named `name` in a location list.
fn location<'a>(listed: &'a Value, name: &str) -> &'a Value {
    listed["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .find(|location| location["name"] == name)
        .expect("a listed region")
}

/// A location list is refused with the status, challenge and body of a read of the same
/// subscription.
#[test]
fn a_location_list_is_refused_like_a_read() {
    let server = Server::start();
    let token = server.token();
    let compare = |id: &str, query: &str, token: Option<&str>, status: u16, code: &str| {
        let read = server.get(&format!("/subscriptions/{id}{query}"), token);
        let listed = server.get(&format!("/subscriptions/{id}/locations{query}"), token);
        assert_eq!(listed.status, status, "{code}: {}", listed.body);
        assert_eq!(listed.json()["error"]["code"], code, "{}", listed.body);
        assert_eq!(listed.status, read.status, "{code}");
        assert_eq!(listed.json(), read.json(), "{code}");
        for header in ["x-ms-failure-cause", "www-authenticate"] {
            assert_eq!(listed.header(header), read.header(header), "{code}");
        }
    };

    let query = format!("?{VERSION}");
    let valid = Some(token.as_str());
    compare(UNKNOWN, &query, valid, 404, "SubscriptionNotFound");
    compare(
        FOREIGN,
        &query,
        valid,
        401,
        "InvalidAuthenticationTokenTenant",
    );
    compare(FIRST, &query, None, 401, "AuthenticationFailed");
    compare(
        FIRST,
        &query,
        Some("not-a-token"),
        401,
        "InvalidAuthenticationToken",
    );
    compare(FIRST, "", valid, 400, "MissingApiVersionParameter");

    let payload = token.split('.').nth(1).expect("a JWS payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
    let exp = claims["exp"].as_i64().expect("an exp claim");
    server.set_time(&instant(exp + 3600));
    compare(FIRST, &query, valid, 401, "ExpiredAuthenticationToken");
}

/// The location list answers only 2022-12-01, so a refusal lists that version alone, even for a
/// version that a subscription read accepts, and for the supported version sent twice.
#[test]
fn a_location_list_answers_one_api_version() {
    let server = Server::start();
    let token = server.token();

    for (query, version) in [
        ("api-version=2099-01-01", "2099-01-01"),
        ("api-version=2021-01-01", "2021-01-01"),
        (
            "api-version=2022-12-01&api-version=2022-12-01",
            "2022-12-01,2022-12-01",
        ),
    ] {
        let refused = server.get(
            &format!("/subscriptions/{FIRST}/locations?{query}"),
            Some(&token),
        );
        assert_eq!(refused.status, 400, "{version}: {}", refused.body);
        assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
        assert_eq!(
            refused.json(),
            json!({"error": {"code": "InvalidApiVersionParameter",
                "message": format!("The api-version '{version}' is invalid. The supported versions are '2022-12-01'.")}})
        );
    }
}
