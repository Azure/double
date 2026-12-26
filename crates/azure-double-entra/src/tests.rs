use std::time::Duration;

use azure_double_provider::{
    Bytes, Gate, Origins,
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
    entra.handle(&Call::new(
        route,
        &[("tenant", TENANT.to_owned())],
        &request,
        &Origins::new(vec![(Host::Authority, "https://localhost/".to_owned())]),
        &Gate::standard(),
    ))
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
    let params = [("tenant", TENANT.to_owned())];
    let origins = Origins::new(vec![(Host::Authority, "https://localhost/".to_owned())]);
    let gate = Gate::standard();
    let response = entra.handle(&Call::new("authorize", &params, &request, &origins, &gate));
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(response.body().to_vec()).expect("page")
}

#[test]
fn a_call_to_an_undeclared_route_is_unsupported() {
    let entra = Entra::new(Arc::new(Directory::new()));
    let response = post(&entra, "undeclared", "/", String::new());
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body: Value = serde_json::from_slice(response.body()).expect("JSON");
    assert_eq!(body["error"], "unsupported_operation");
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

#[test]
fn a_tenant_takes_the_waiting_spare_key_and_keeps_it() {
    let mut entra = Entra::new(Arc::new(Directory::new()));
    spare::tests::fill(&mut entra.spare);
    let waiting = entra.spare.kid().expect("a spare key waits");

    let first = entra.key("tenant-a").expect("a signing key");
    let again = entra.key("tenant-a").expect("a signing key");
    let other = entra.key("tenant-b").expect("a signing key");

    assert_eq!(first.jwk()["kid"], waiting);
    assert_eq!(again.jwk()["kid"], waiting);
    assert_ne!(other.jwk()["kid"], waiting);
}

#[test]
fn serving_the_authority_starts_generating_a_spare_key() {
    let entra = Entra::new(Arc::new(Directory::new()));

    entra.serving(&[Host::Portal, Host::Authority]);

    assert!(!entra.spare.is_empty());
}

#[test]
fn creating_the_authority_or_serving_other_hosts_starts_no_spare_key() {
    let entra = Entra::new(Arc::new(Directory::new()));
    assert!(entra.spare.is_empty());

    entra.serving(&[Host::Portal, Host::Graph]);

    assert!(entra.spare.is_empty());
}

#[test]
fn a_tenant_that_asks_while_the_spare_key_is_generated_generates_its_own_at_once() {
    let mut entra = Entra::new(Arc::new(Directory::new()));
    let release = spare::tests::held(&entra.spare);

    // The fill can't finish until the release, so the request finishes first only if it doesn't
    // wait. It runs on its own thread, and the release always comes, so a regression fails the
    // test instead of hanging it. Both threads are joined before anything is checked, so a
    // failed check never leaves either one running.
    let (finished, released, own) = std::thread::scope(|scope| {
        let (done, request_done) = std::sync::mpsc::channel();
        let entra = &entra;
        let request = scope.spawn(move || {
            let key = entra.key("tenant-a");
            done.send(()).expect("the test waits for the request");
            key
        });
        let finished = request_done.recv_timeout(Duration::from_secs(30)).is_ok();
        let released = release.send(());
        let own = request.join();
        (finished, released, own)
    });
    spare::tests::finish(&mut entra.spare);
    released.expect("the fill waits for the release");
    let own = own
        .expect("the request thread finishes")
        .expect("a signing key");
    assert!(finished, "the request waited for the spare key's fill");
    let waiting = entra.spare.kid().expect("the fill left a spare key");
    assert_ne!(own.jwk()["kid"], waiting);
    assert_eq!(
        entra.key("tenant-b").expect("a signing key").jwk()["kid"],
        waiting
    );
}

#[test]
fn a_tenant_that_takes_the_spare_key_starts_the_next_one() {
    let mut entra = Entra::new(Arc::new(Directory::new()));
    spare::tests::fill(&mut entra.spare);

    entra.key("tenant-a").expect("a signing key");

    assert!(!entra.spare.is_empty(), "no next spare key was started");
}

/// `sign_in_names` lists exactly the users that sign in with their own name, by the account
/// picker or by their test password.
#[test]
fn sign_in_names_lists_the_users_that_sign_in() {
    let password = "Fictional-Pass-1!";
    let user = |id: &str, name: &str, kind: Option<&str>, enabled: bool, keyed: bool| {
        let mut user = json!({"id": id, "userPrincipalName": name, "accountEnabled": enabled});
        if let Some(kind) = kind {
            user["userType"] = json!(kind);
        }
        if keyed {
            user["passwordProfile"] = json!({"password": password});
        }
        user
    };
    let document = json!({
        "organization": {"id": TENANT, "verifiedDomains": [{"name": "tenant.example"}]},
        "users": [
            user("a1111111-1111-4111-8111-111111111111", "Picked@tenant.example", Some("Member"), true, false),
            user("a2222222-2222-4222-8222-222222222222", "keyed@tenant.example", Some("Member"), true, true),
            user("a3333333-3333-4333-8333-333333333333", "off@tenant.example", Some("Member"), false, true),
            user("a4444444-4444-4444-8444-444444444444", "guest_home.example#EXT#@tenant.example", Some("Guest"), true, true),
            user("a5555555-5555-4555-8555-555555555555", "visitor_home.example#EXT#@tenant.example", Some("Guest"), true, false),
            user("a6666666-6666-4666-8666-666666666666", "untyped@tenant.example", None, true, true),
        ],
    });
    let directory = Directory::new();
    let tenant = directory
        .import(document.as_object().expect("tenant document"), None)
        .expect("import");

    let listed = sign_in_names(&*tenant);

    assert_eq!(
        listed,
        [
            "guest_home.example#EXT#@tenant.example",
            "keyed@tenant.example",
            "Picked@tenant.example",
        ]
    );
    for user in tenant.users() {
        let name = text(user.graph(), "userPrincipalName");
        let signs_in = [("pick", None), ("password", Some(password))]
            .into_iter()
            .any(|(path, password)| {
                let mut fields = HashMap::from([
                    ("path".to_owned(), path.to_owned()),
                    ("username".to_owned(), name.to_owned()),
                ]);
                if let Some(password) = password {
                    fields.insert("password".to_owned(), password.to_owned());
                }
                authenticate(&*tenant, &fields).is_some()
            });
        assert_eq!(listed.contains(&name), signs_in, "{name}");
    }
}
