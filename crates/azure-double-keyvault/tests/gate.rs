//! Key Vault asks the core's authorization point for the decision on what its own checks found,
//! and answers as the decision says. These tests use no authority, so they cover the checks that
//! need none: a request that carries no token.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use azure_double_ambient::{ServiceClock, Space};
use azure_double_directory::Directory;
use azure_double_keyvault::KeyVault;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::http::header::WWW_AUTHENTICATE;
use azure_double_provider::{
    Ask, Authorizer, Bytes, Call, Decision, Gate, Host, Manage, Origins, Peer, Provider, Reason,
    Record, Refusal, Reply, Request, Response, Verdict, http,
};
use serde_json::{Map, Value, json};

const TENANT: &str = "11111111-1111-4111-8111-111111111111";

/// An authorization point that lets through each request the vault refused and offered an
/// identity for, and otherwise returns the vault's verdict as it is.
#[derive(Debug)]
struct LetsRefusalsThrough;

impl Authorizer for LetsRefusalsThrough {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        match ask.verdict {
            Verdict::Refused(Refusal {
                stage,
                accept_all: Some(principal),
                ..
            }) => Decision::Allow {
                principal,
                reason: Reason::AcceptAll { overridden: stage },
            },
            Verdict::Refused(refusal) => Decision::Deny {
                response: refusal.response,
                reason: Reason::Provider,
            },
            Verdict::Accepted(principal) => Decision::Allow {
                principal,
                reason: Reason::Provider,
            },
        }
    }
}

/// An authorization point that refuses everything with `418`, the vault's verdict aside.
#[derive(Debug)]
struct Teapot;

impl Authorizer for Teapot {
    fn decide(&self, _ask: Ask<'_>) -> Decision {
        let mut response = Response::new(Bytes::from_static(b"the core refuses"));
        *response.status_mut() = http::StatusCode::IM_A_TEAPOT;
        Decision::Deny {
            response,
            reason: Reason::Provider,
        }
    }
}

/// An authorization point that refuses everything with a body that says what it was asked.
#[derive(Debug)]
struct Echo;

impl Authorizer for Echo {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        let found = match &ask.verdict {
            Verdict::Refused(refusal) => format!(
                "{:?} {:?}",
                refusal.stage,
                refusal
                    .accept_all
                    .as_ref()
                    .and_then(|principal| principal.tenant_id.as_deref())
            ),
            Verdict::Accepted(_) => "accepted".to_owned(),
        };
        let body = format!(
            "{:?} {:?} {} {} {found}",
            ask.plane, ask.host, ask.action, ask.scope
        );
        Decision::Deny {
            response: Response::new(Bytes::from(body)),
            reason: Reason::Provider,
        }
    }
}

fn request(method: http::Method, path: &str, body: &'static str) -> Request {
    http::Request::builder()
        .method(method)
        .uri(path)
        .body(Bytes::from_static(body.as_bytes()))
        .expect("a valid request")
}

fn set(value: &'static str) -> Request {
    request(http::Method::PUT, "/secrets/s1?api-version=7.5", value)
}

fn get() -> Request {
    request(http::Method::GET, "/secrets/s1?api-version=7.5", "")
}

/// Sends `request` to `vault` as the route `route` of secret `s1`, through `gate`.
fn send(vault: &KeyVault, gate: &Gate, route: &'static str, request: &Request) -> Response {
    let origins = Origins::new(vec![(Host::KeyVault, "http://127.0.0.1:7404/".to_owned())]);
    vault.handle(&Call::new(
        route,
        &[("name", "s1".to_owned())],
        request,
        &origins,
        gate,
    ))
}

fn body(response: &Response) -> Value {
    serde_json::from_slice(response.body()).expect("a JSON body")
}

/// A vault with an empty tenant store, on a clock of its own.
fn vault() -> KeyVault {
    KeyVault::with_clock(Arc::new(Directory::new()), ServiceClock::new())
}

/// What `vault` says of the caller's network in its answer to a request from `connection`.
fn network(vault: &KeyVault, connection: &str) -> Option<String> {
    let mut request = get();
    let peer = Peer(connection.parse().expect("a socket address"));
    request.extensions_mut().insert(peer);
    let response = send(
        vault,
        &Gate::new(Arc::new(LetsRefusalsThrough)),
        "get-secret",
        &request,
    );
    assert_eq!(request.extensions().get::<Peer>(), Some(&peer));
    let network = response.headers().get("x-ms-keyvault-network-info")?;
    Some(network.to_str().expect("text").to_owned())
}

#[test]
fn an_answer_names_the_callers_address_as_the_environment_has_it() {
    let described = |address| format!("conn_type=Ipv4;addr={address};act_addr_fam=InterNetwork;");
    let connection = "192.0.2.1:50000";
    assert_eq!(network(&vault(), connection), Some(described("192.0.2.1")));

    let mut space = Space::default();
    space.set_network_address("198.51.100.7".parse().expect("an address"));
    assert_eq!(
        network(&vault().with_space(space), connection),
        Some(described("198.51.100.7"))
    );
}

/// Azure's recording shows no IPv6 caller, so the header's form for one isn't known.
#[test]
fn an_answer_to_an_ipv6_caller_has_no_network_description() {
    assert_eq!(network(&vault(), "[2001:db8::1]:50000"), None);
    assert_eq!(
        network(&vault(), "[::ffff:192.0.2.1]:50000").as_deref(),
        Some("conn_type=Ipv4;addr=192.0.2.1;act_addr_fam=InterNetwork;")
    );
}

/// A directory with the tenant imported.
fn tenant_directory() -> Arc<Directory> {
    let directory = Arc::new(Directory::new());
    let tenant = json!({"organization": {"id": TENANT}});
    directory
        .import(tenant.as_object().expect("an object"), None)
        .expect("the tenant imports");
    directory
}

/// A vault that a tenant and an authority are configured for.
fn configured() -> KeyVault {
    let vault = KeyVault::with_clock(tenant_directory(), ServiceClock::new());
    configure_protection(&vault, false, None);
    vault
}

/// Configures `vault` for the tenant and authority, with purge protection on when `protected`,
/// over the configuration at version `replaces`, and returns the new configuration's version.
fn configure_protection(vault: &KeyVault, protected: bool, replaces: Option<u64>) -> u64 {
    let input = Map::from_iter([(
        "document".to_owned(),
        json!({"tenant": TENANT, "authority": "http://127.0.0.1:7499/", "grants": {},
            "purgeProtection": protected}),
    )]);
    let origins = Origins::new(Vec::new());
    let reply = vault
        .manage(&Manage {
            operation: "key-vault-configure",
            input: &input,
            if_match: replaces,
            origins: &origins,
        })
        .expect("the vault configures");
    let Reply::Item(Record {
        version: Some(version),
        ..
    }) = reply
    else {
        panic!("the configuration and its version");
    };
    version
}

/// An authorization point that turns the vault's purge protection on while it decides, as an
/// update landing between a request's authorization and its dispatch does, and then lets the
/// request through as [`LetsRefusalsThrough`] does.
#[derive(Debug)]
struct ProtectsWhileDeciding {
    vault: Arc<KeyVault>,
    version: u64,
}

impl Authorizer for ProtectsWhileDeciding {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        configure_protection(&self.vault, true, Some(self.version));
        LetsRefusalsThrough.decide(ask)
    }
}

/// A purge runs under the one settings snapshot its authorization read. Purge protection turned on
/// after that read and before the purge doesn't refuse it halfway, with the grants of one
/// snapshot and the protection of another.
#[test]
fn a_purge_follows_the_settings_it_was_authorized_with() {
    let vault = Arc::new(KeyVault::with_clock(
        tenant_directory(),
        ServiceClock::new(),
    ));
    let version = configure_protection(&vault, false, None);
    let through = || Gate::new(Arc::new(LetsRefusalsThrough));
    let response = send(&vault, &through(), "set-secret", &set(r#"{"value":"x"}"#));
    assert_eq!(response.status(), http::StatusCode::OK);
    let delete = request(http::Method::DELETE, "/secrets/s1?api-version=7.5", "");
    let response = send(&vault, &through(), "delete-secret", &delete);
    assert_eq!(response.status(), http::StatusCode::OK);

    let purge = request(
        http::Method::DELETE,
        "/deletedsecrets/s1?api-version=7.5",
        "",
    );
    let gate = Gate::new(Arc::new(ProtectsWhileDeciding {
        vault: Arc::clone(&vault),
        version,
    }));
    let response = send(&vault, &gate, "purge-secret", &purge);
    assert_eq!(
        response.status(),
        http::StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(response.body())
    );

    // The next purge reads the protection the update turned on.
    let response = send(&vault, &through(), "purge-secret", &purge);
    assert_eq!(response.status(), http::StatusCode::FORBIDDEN);
}

/// A response reports the `recoveryLevel` of the settings its authorization read. Purge
/// protection turned on after that read reaches the next response, not the current one.
#[test]
fn a_response_reports_the_recovery_level_it_was_authorized_with() {
    let vault = Arc::new(KeyVault::with_clock(
        tenant_directory(),
        ServiceClock::new(),
    ));
    let version = configure_protection(&vault, false, None);
    let through = || Gate::new(Arc::new(LetsRefusalsThrough));
    let response = send(&vault, &through(), "set-secret", &set(r#"{"value":"x"}"#));
    assert_eq!(response.status(), http::StatusCode::OK);

    let gate = Gate::new(Arc::new(ProtectsWhileDeciding {
        vault: Arc::clone(&vault),
        version,
    }));
    let response = send(&vault, &gate, "get-secret", &get());
    assert_eq!(
        response.status(),
        http::StatusCode::OK,
        "{}",
        String::from_utf8_lossy(response.body())
    );
    assert_eq!(
        body(&response)["attributes"]["recoveryLevel"],
        "Recoverable+Purgeable"
    );

    let response = send(&vault, &through(), "get-secret", &get());
    assert_eq!(response.status(), http::StatusCode::OK);
    assert_eq!(
        body(&response)["attributes"]["recoveryLevel"],
        "Recoverable"
    );
}

/// A vault that a tenant and an authority are configured for, named `contoso`, the one name it
/// answers under a wildcard origin.
fn contoso() -> KeyVault {
    let directory = Arc::new(Directory::new());
    let tenant = json!({"organization": {"id": TENANT}});
    directory
        .import(tenant.as_object().expect("an object"), None)
        .expect("the tenant imports");
    let vault = KeyVault::with_clock(directory, ServiceClock::new());
    configure(
        &vault,
        json!({
            "tenant": TENANT,
            "authority": "http://127.0.0.1:7499/",
            "vaultName": "contoso",
            "grants": {},
        }),
        None,
    );
    vault
}

/// With the standard gate a request that carries no token gets the vault's own `401` and its
/// challenge, and nothing is stored.
#[test]
fn the_standard_gate_gives_a_request_without_a_token_the_vaults_own_challenge() {
    let vault = vault();
    let gate = Gate::standard();

    let response = send(&vault, &gate, "set-secret", &set(r#"{"value":"x"}"#));

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
    let challenge = response
        .headers()
        .get(WWW_AUTHENTICATE)
        .expect("a challenge")
        .to_str()
        .expect("text");
    assert_eq!(
        challenge,
        concat!(
            r#"Bearer authorization="http://localhost/common", "#,
            r#"resource="http://127.0.0.1""#
        )
    );
    assert_eq!(body(&response)["error"]["code"], "Unauthorized");
    assert!(!gate.overridden());
    let read = send(
        &vault,
        &Gate::new(Arc::new(LetsRefusalsThrough)),
        "get-secret",
        &get(),
    );
    assert_eq!(
        read.status(),
        http::StatusCode::NOT_FOUND,
        "nothing was set"
    );
}

/// Under Azure Double's own cloud with a suffix other than the default, a vault reached at
/// `<vault>.vault.<suffix>` challenges for `vault.<suffix>` with the vault's port, as a public
/// vault at `<vault>.vault.azure.net` challenges for `vault.azure.net`.
#[test]
fn a_vault_under_another_suffix_challenges_for_that_suffix() {
    let vault = contoso();
    let gate = Gate::standard();
    let origins = Origins::new(vec![(
        Host::KeyVault,
        "https://*.vault.other.localhost:7404/".to_owned(),
    )])
    .with_cloud(CloudProfile::azure_double("other.localhost").expect("a valid suffix"));
    let request = http::Request::builder()
        .method(http::Method::GET)
        .uri("/secrets/s1?api-version=7.5")
        .header("host", "contoso.vault.other.localhost:7404")
        .body(Bytes::new())
        .expect("a valid request");

    let response = vault.handle(&Call::new(
        "get-secret",
        &[("name", "s1".to_owned())],
        &request,
        &origins,
        &gate,
    ));

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
    let challenge = response
        .headers()
        .get(WWW_AUTHENTICATE)
        .expect("a challenge")
        .to_str()
        .expect("text");
    assert!(
        challenge.contains(r#"resource="https://vault.other.localhost:7404""#),
        "{challenge}"
    );
}

/// A vault under the suffix challenges for its own name without the vault's label, the DNS
/// suffix a client registers for the wildcard origin, whatever label the wildcard sits under.
#[test]
fn a_vault_challenges_for_the_dns_suffix_its_wildcard_registers() {
    let vault = contoso();
    let gate = Gate::standard();
    let origins = Origins::new(vec![(
        Host::KeyVault,
        "https://*.keys.other.localhost:7404/".to_owned(),
    )])
    .with_cloud(CloudProfile::azure_double("other.localhost").expect("a valid suffix"));
    let request = http::Request::builder()
        .method(http::Method::GET)
        .uri("/secrets/s1?api-version=7.5")
        .header("host", "contoso.keys.other.localhost:7404")
        .body(Bytes::new())
        .expect("a valid request");

    let response = vault.handle(&Call::new(
        "get-secret",
        &[("name", "s1".to_owned())],
        &request,
        &origins,
        &gate,
    ));

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
    let challenge = response
        .headers()
        .get(WWW_AUTHENTICATE)
        .expect("a challenge")
        .to_str()
        .expect("text");
    assert!(
        challenge.contains(&format!(
            r#"resource="https://{0}""#,
            origins
                .key_vault_dns_suffix()
                .expect("a wildcard origin has a DNS suffix")
        )),
        "{challenge}"
    );
}

/// A gate whose authorizer lets a refusal through serves the same two calls, a set and a get,
/// with no token, and the gate reports that it overrode the vault.
#[test]
fn a_gate_that_lets_refusals_through_serves_a_set_and_a_get_without_a_token() {
    let vault = vault();

    let setting = Gate::new(Arc::new(LetsRefusalsThrough));
    let response = send(&vault, &setting, "set-secret", &set(r#"{"value":"x"}"#));
    assert_eq!(
        response.status(),
        http::StatusCode::OK,
        "{}",
        body(&response)
    );
    assert!(setting.overridden());

    let getting = Gate::new(Arc::new(LetsRefusalsThrough));
    let response = send(&vault, &getting, "get-secret", &get());
    assert_eq!(
        response.status(),
        http::StatusCode::OK,
        "{}",
        body(&response)
    );
    assert_eq!(body(&response)["value"], "x");
    assert!(getting.overridden());
}

/// The authorizer's refusal is the answer, whatever the vault concluded, and the request goes no
/// further.
#[test]
fn a_denial_from_the_authorizer_is_the_answer_and_stores_nothing() {
    let vault = vault();

    let response = send(
        &vault,
        &Gate::new(Arc::new(Teapot)),
        "set-secret",
        &set(r#"{"value":"x"}"#),
    );

    assert_eq!(response.status(), http::StatusCode::IM_A_TEAPOT);
    let read = send(
        &vault,
        &Gate::new(Arc::new(LetsRefusalsThrough)),
        "get-secret",
        &get(),
    );
    assert_eq!(
        read.status(),
        http::StatusCode::NOT_FOUND,
        "nothing was set"
    );
}

/// What the vault asks is on the data plane, for the host of the vault, with the permission's name
/// as the action and the request path as the scope, and its refusal stage and the tenant it offers
/// for an override are the ones its checks found.
#[test]
fn the_vault_asks_on_the_data_plane_with_its_permission_and_the_request_path() {
    let unconfigured = send(
        &vault(),
        &Gate::new(Arc::new(Echo)),
        "set-secret",
        &set(r#"{"value":"x"}"#),
    );
    assert_eq!(
        String::from_utf8_lossy(unconfigured.body()),
        "Data KeyVault set /secrets/s1 Authentication None"
    );

    let configured = send(
        &configured(),
        &Gate::new(Arc::new(Echo)),
        "get-secret",
        &get(),
    );
    assert_eq!(
        String::from_utf8_lossy(configured.body()),
        format!("Data KeyVault get /secrets/s1 Authentication Some(\"{TENANT}\")")
    );
}

/// The vault dates each secret version from the clock it's given, so a test that moves that clock
/// moves the vault's dates with it.
#[test]
fn the_vault_dates_secret_versions_from_the_clock_it_is_given() {
    let clock = ServiceClock::new();
    let vault = KeyVault::with_clock(Arc::new(Directory::new()), clock.clone());
    let gate = Gate::new(Arc::new(LetsRefusalsThrough));
    clock.stop(None).expect("the clock stops");
    let created = |seconds: u64| {
        clock
            .set(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds), None)
            .expect("the stopped clock sets and stays stopped");
        let response = send(&vault, &gate, "set-secret", &set(r#"{"value":"x"}"#));
        assert_eq!(
            response.status(),
            http::StatusCode::OK,
            "{}",
            body(&response)
        );
        body(&response)["attributes"]["created"].clone()
    };

    assert_eq!(created(1_900_000_000), 1_900_000_000);
    assert_eq!(created(2_000_000_000), 2_000_000_000);
}

/// Configures `vault` with `document` as `key-vault-configure` does, replacing the configuration
/// at version `if_match` when one exists.
fn configure(vault: &KeyVault, document: Value, if_match: Option<u64>) {
    let input = Map::from_iter([("document".to_owned(), document)]);
    vault
        .manage(&Manage {
            operation: "key-vault-configure",
            input: &input,
            if_match,
            origins: &Origins::new(Vec::new()),
        })
        .expect("the vault configures");
}

const PRINCIPAL: &str = "33333333-3333-4333-8333-333333333333";

/// An authorization point that returns the vault's verdict as it is.
#[derive(Debug)]
struct Verdicts;

impl Authorizer for Verdicts {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        match ask.verdict {
            Verdict::Refused(refusal) => Decision::Deny {
                response: refusal.response,
                reason: Reason::Provider,
            },
            Verdict::Accepted(principal) => Decision::Allow {
                principal,
                reason: Reason::Provider,
            },
        }
    }
}

/// A vault under a wildcard origin challenges a request for the wildcard's parent resource, from the
/// configured authority. Renaming the vault moves it: the old name is then misdirected to the new
/// one. A change that lands while a request is in flight is covered in the crate's routing tests.
#[test]
fn a_wildcard_vault_challenges_for_the_parent_resource_and_a_rename_moves_it() {
    let directory = Arc::new(Directory::new());
    let tenant = json!({"organization": {"id": TENANT}});
    directory
        .import(tenant.as_object().expect("an object"), None)
        .expect("the tenant imports");
    let vault = Arc::new(KeyVault::with_clock(directory, ServiceClock::new()));
    configure(
        &vault,
        json!({
            "tenant": TENANT,
            "authority": "http://127.0.0.1:7499/",
            "vaultName": "contoso",
            "grants": {},
        }),
        None,
    );
    let origins = Origins::new(vec![(
        Host::KeyVault,
        "https://*.vault.azure-double.localhost:7404/".to_owned(),
    )]);
    let to_contoso = || {
        http::Request::builder()
            .method(http::Method::PUT)
            .uri("https://contoso.vault.azure-double.localhost:7404/secrets/s1?api-version=7.5")
            .body(Bytes::from_static(br#"{"value":"x"}"#))
            .expect("a valid request")
    };
    let gate = Gate::new(Arc::new(Verdicts));
    let request = to_contoso();
    let params = [("name", "s1".to_owned())];
    let call = Call::new("set-secret", &params, &request, &origins, &gate);

    let challenged = vault.handle(&call);

    assert_eq!(challenged.status(), http::StatusCode::UNAUTHORIZED);
    let challenge = challenged
        .headers()
        .get(WWW_AUTHENTICATE)
        .expect("a challenge")
        .to_str()
        .expect("text");
    assert!(
        challenge.contains(&format!("authorization=\"http://127.0.0.1:7499/{TENANT}\"")),
        "the challenge names the configured authority: {challenge}"
    );
    assert!(
        challenge.ends_with(r#"resource="https://vault.azure-double.localhost:7404""#),
        "vaults under the wildcard share its parent resource: {challenge}"
    );

    configure(
        &vault,
        json!({
            "tenant": TENANT,
            "authority": "http://127.0.0.1:7498/",
            "vaultName": "fabrikam",
            "grants": {(PRINCIPAL): ["get", "set"]},
        }),
        Some(1),
    );
    let request = to_contoso();
    let next = vault.handle(&Call::new(
        "set-secret",
        &[("name", "s1".to_owned())],
        &request,
        &origins,
        &Gate::new(Arc::new(LetsRefusalsThrough)),
    ));
    assert_eq!(next.status(), http::StatusCode::MISDIRECTED_REQUEST);
    assert_eq!(
        String::from_utf8_lossy(next.body()),
        "Misdirected request: this listener doesn't serve contoso.vault.azure-double.localhost. It serves fabrikam.vault.azure-double.localhost.\n"
    );
}
