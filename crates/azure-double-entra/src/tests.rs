use std::time::Duration;

use azure_double_provider::{
    Bytes, Origins,
    http::{
        Request,
        header::{CONTENT_TYPE, LOCATION},
    },
};

use super::{protocol::encode, *};

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const USER: &str = "33333333-3333-4333-8333-333333333333";
const RESOURCE: &str = "44444444-4444-4444-8444-444444444444";
const CLIENT_SP: &str = "55555555-5555-4555-8555-555555555555";
const CALLBACK: &str = "http://localhost/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn post(entra: &Entra, route: &'static str, uri: &str, body: String) -> Response {
    let request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Bytes::from(body))
        .expect("request");
    entra.handle(&Call {
        route,
        params: &[("tenant", TENANT.to_owned())],
        request: &request,
        origins: &Origins::new(vec![(Host::Authority, "https://localhost/".to_owned())]),
    })
}

fn scenario(enabled: bool) -> (Entra, ServiceClock, String, String) {
    let directory = Arc::new(Directory::new());
    let password = opaque().expect("synthetic password");
    let document = json!({
        "organization": {"id": TENANT, "verifiedDomains": [{"name": "tenant.example"}]},
        "users": [{"id": USER, "userPrincipalName": "member@tenant.example",
            "displayName": "Alice Example", "userType": "Member", "accountEnabled": enabled,
            "passwordProfile": {"password": password}}],
        "applications": [{"id": CLIENT, "appId": CLIENT,
            "publicClient": {"redirectUris": [CALLBACK]}}],
        "servicePrincipals": [{"id": CLIENT_SP, "appId": CLIENT},
            {"id": RESOURCE, "appId": RESOURCE, "servicePrincipalNames": ["api://synthetic"]}],
        "oauth2PermissionGrants": [{"id": "consent", "clientId": CLIENT_SP,
            "resourceId": RESOURCE, "consentType": "AllPrincipals", "scope": "read"}]
    });
    directory
        .import(document.as_object().expect("tenant document"), None)
        .expect("import");
    let issued = UNIX_EPOCH + Duration::from_hours(500_000);
    let clock = ServiceClock::new();
    clock.stop(None).expect("an unversioned change applies");
    clock
        .set(issued, None)
        .expect("an unversioned change applies");
    let entra = Entra::with_clock(directory, clock.clone());
    let challenge = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
    let uri = format!(
        "/{TENANT}/oauth2/v2.0/authorize?client_id={CLIENT}&redirect_uri={}&response_type=code&scope={}&code_challenge={challenge}&code_challenge_method=S256",
        encode(CALLBACK),
        encode("api://synthetic/read openid offline_access")
    );
    (entra, clock, uri, password)
}

fn page(entra: &Entra, uri: &str) -> String {
    let request = Request::builder().uri(uri).body(Bytes::new()).expect("get");
    let response = entra.handle(&Call {
        route: "authorize",
        params: &[("tenant", TENANT.to_owned())],
        request: &request,
        origins: &Origins::new(vec![(Host::Authority, "https://localhost/".to_owned())]),
    });
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(response.body().to_vec()).expect("page")
}

#[test]
fn picker_posts_one_enabled_account_without_a_password() {
    let (entra, _, uri, password) = scenario(true);
    let html = page(&entra, &uri);
    assert!(html.contains("Alice Example") && !html.contains(&password));
    let choice = "path=pick&username=member%40tenant.example";
    let response = post(
        &entra,
        "authorize",
        &format!("{uri}&state=abc"),
        choice.into(),
    );
    assert_eq!(response.status(), StatusCode::FOUND);
    let location = response.headers()[LOCATION].to_str().expect("callback");
    assert!(location.starts_with(&format!("{CALLBACK}?code=")) && location.ends_with("&state=abc"));

    let (disabled, _, uri, _) = scenario(false);
    let empty = page(&disabled, &uri);
    assert!(empty.contains("No enabled test accounts") && !empty.contains("Alice Example"));
    let rejected = post(&disabled, "authorize", &uri, choice.into());
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    assert!(!rejected.headers().contains_key(SET_COOKIE));
}

#[test]
fn authorization_code_expires_after_one_minute() {
    let (entra, clock, uri, password) = scenario(true);
    let issued = UNIX_EPOCH + Duration::from_hours(500_000);
    let codes: Vec<_> = (0..2)
        .map(|_| {
            let response = post(
                &entra,
                "authorize",
                &uri,
                format!(
                    "username=member%40tenant.example&password={}",
                    encode(&password)
                ),
            );
            assert_eq!(response.status(), StatusCode::FOUND);
            let location = response.headers()[LOCATION].to_str().expect("callback");
            form(location.split_once('?').expect("callback query").1)["code"].clone()
        })
        .collect();
    for (seconds, code) in [59, 61].into_iter().zip(codes) {
        clock
            .set(issued + Duration::from_secs(seconds), None)
            .expect("an unversioned change applies");
        let response = post(
            &entra,
            "token",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            format!(
                "grant_type=authorization_code&client_id={CLIENT}&redirect_uri={}&code={}&code_verifier={VERIFIER}",
                encode(CALLBACK),
                encode(&code)
            ),
        );
        let body: Value = serde_json::from_slice(response.body()).expect("token response");
        if seconds == 59 {
            assert_eq!(response.status(), StatusCode::OK);
            assert!(body["access_token"].is_string());
            assert!(body["id_token"].is_string());
            assert!(body["refresh_token"].is_string());
        } else {
            assert_eq!(body["error"], "invalid_grant");
            for field in ["access_token", "id_token", "refresh_token"] {
                assert!(body.get(field).is_none(), "{field} returned after expiry");
            }
        }
    }
}
