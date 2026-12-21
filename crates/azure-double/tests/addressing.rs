//! Runs `azure-double start` and `azure-double certificate names` with each `--addressing` and
//! checks the names each serves: the default, where each service is at `https://localhost:<port>`
//! with the public cloud's identities, and Azure Double's own cloud, where each service is at
//! `https://<service>.<name-suffix>:<port>` with identities derived from the suffix. Every name
//! is certified by a leaf from the installation root, so a client that trusts only that root
//! reaches each one.
//!
//! The test that runs each addressing's defaults binds the documented ports 7401 to 7404, so it
//! runs them one after another in one test. Every test file runs in the same process at the same
//! time, so no other test may bind those ports.

use crate::support::authority::{form, parameter};
use crate::support::child;
use crate::support::tls_client;
use crate::support::unseeded;
use std::net::TcpStream;
use std::process::ExitStatus;
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use child::{Child, HANG_LIMIT};
use ring::digest;
use rustls::pki_types::ServerName;
use rustls::{CertificateError, ClientConfig, ClientConnection};
use serde_json::{Value, json};
use tls_client::{StateHome, client, exchange_at, export_root, get, get_at, request_at};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const METADATA: &str = "/metadata/endpoints?api-version=2022-09-01";
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const SUBSCRIPTION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const PRINCIPAL: &str = "3333cccc-3333-4333-8333-33333333cccc";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const SECRET: &str = "synthetic-client-secret";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const RESOURCE_MANAGER_APPLICATION: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const GRAPH_PRINCIPAL: &str = "88888888-8888-4888-8888-888888888888";
const USER: &str = "99999999-9999-4999-8999-999999999999";
const PASSWORD: &str = "synthetic-user-password";
const CALLBACK: &str = "http://127.0.0.1:5381/callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

#[test]
fn each_addressing_serves_its_names_over_https_with_its_profile() {
    let state = StateHome::new("addressing-defaults");

    let server = Server::start(&state, &["--portal-port", "0", "--key-vault-port", "0"]);
    let endpoints = &server.ready["endpoints"];
    assert_eq!(endpoints["resourceManager"], "https://localhost:7401/");
    assert_eq!(endpoints["authority"], "https://localhost:7402/");
    assert_eq!(endpoints["graph"], "https://localhost:7403/");
    let trusts_root = client(&export_root(BIN, &state));
    let metadata = published(get(&trusts_root, 7401, METADATA));
    assert_eq!(metadata["name"], "AzureDouble", "{metadata}");
    assert_eq!(
        metadata["authentication"]["audiences"][0], "https://management.core.windows.net/",
        "{metadata}"
    );
    drop(server);

    for suffix in ["azure-double.localhost", "other.localhost"] {
        let mut args = vec!["--addressing", "named", "--portal-port", "0"];
        if suffix != "azure-double.localhost" {
            args.extend(["--name-suffix", suffix]);
        }
        let server = Server::start(&state, &args);
        let endpoints = &server.ready["endpoints"];
        for (endpoint, service, port) in [
            ("resourceManager", "management", 7401),
            ("authority", "login", 7402),
            ("graph", "graph", 7403),
            ("keyVault", "*.vault", 7404),
        ] {
            assert_eq!(
                endpoints[endpoint],
                format!("https://{service}.{suffix}:{port}/"),
                "{endpoints}"
            );
        }
        let management = format!("management.{suffix}");
        let metadata = published(get_at(&trusts_root, &management, 7401, METADATA));
        assert_eq!(metadata["name"], suffix, "{metadata}");
        assert_eq!(
            metadata["authentication"]["audiences"],
            json!([format!("https://{management}/")]),
            "{metadata}"
        );
        assert_eq!(
            metadata["suffixes"]["keyVaultDns"],
            format!("vault.{suffix}:7404"),
            "{metadata}"
        );
        for (name, port) in [
            (format!("login.{suffix}"), 7402),
            (format!("graph.{suffix}"), 7403),
            (format!("contoso.vault.{suffix}"), 7404),
        ] {
            reaches(&trusts_root, &name, port);
        }
        name_the_vault(&server, "contoso");
        let (status, head, _) = exchange_at(
            &trusts_root,
            &format!("contoso.vault.{suffix}"),
            7404,
            "/secrets/greeting?api-version=7.5",
        );
        assert_eq!(status, 401, "{head}");
        assert!(
            head.contains(&format!(
                r#"resource="https://vault.{suffix}:7404", scope="https://vault.{suffix}:7404/.default""#
            )),
            "a vault under {suffix} challenges for vault.{suffix}: {head}"
        );
        let (status, head, body) = exchange_at(
            &trusts_root,
            &format!("fabrikam.vault.{suffix}"),
            7404,
            "/secrets/greeting?api-version=7.5",
        );
        assert_eq!(status, 421, "{head}");
        assert_eq!(
            String::from_utf8_lossy(&body),
            format!(
                "Misdirected request: this listener doesn't serve fabrikam.vault.{suffix}. \
                 It serves contoso.vault.{suffix}.\n"
            ),
            "only the configured vault answers under {suffix}"
        );
    }
}

/// An origin under the name suffix gets its certificate from the installation root, as each
/// default origin does, so it needs no `--host-certificate`.
#[test]
fn an_origin_under_the_name_suffix_is_certified_by_the_installation_root() {
    let state = StateHome::new("addressing-explicit-origin");
    let server = Server::start(
        &state,
        &[
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--key-vault-port",
            "0",
            "--graph-origin",
            "https://graph.azure-double.localhost:0",
        ],
    );
    let port = server.ready["endpoints"]["graph"]
        .as_str()
        .and_then(|url| url.strip_prefix("https://graph.azure-double.localhost:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or_else(|| panic!("{} reports the Graph origin", server.ready));
    let trusts_root = client(&export_root(BIN, &state));
    reaches(&trusts_root, "graph.azure-double.localhost", port);
}

/// Each HTTPS listener presents a leaf from the installation root for its own names only, so a
/// client that reaches one listener by another listener's name rejects the handshake instead of
/// reaching the wrong service.
#[test]
fn each_listener_presents_a_leaf_only_for_its_own_names() {
    let state = StateHome::new("addressing-listener-leaves");
    let server = Server::start(
        &state,
        &[
            "--addressing",
            "named",
            "--name-suffix",
            "leaves.localhost",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--graph-origin",
            "https://graph.leaves.localhost:0",
            "--key-vault-origin",
            "https://*.vault.leaves.localhost:0",
        ],
    );
    let (graph, key_vault) = (port_of(&server, "graph"), port_of(&server, "keyVault"));
    assert_ne!(graph, key_vault, "{}", server.ready);
    let trusts_root = client(&export_root(BIN, &state));
    for (name, port) in [
        ("graph.leaves.localhost", graph),
        ("contoso.vault.leaves.localhost", key_vault),
    ] {
        handshake_at(&trusts_root, name, port)
            .unwrap_or_else(|error| panic!("{name}:{port}: {error}"));
    }
    for (name, port) in [
        ("graph.leaves.localhost", key_vault),
        ("contoso.vault.leaves.localhost", graph),
    ] {
        let refused = handshake_at(&trusts_root, name, port);
        assert!(
            matches!(
                refused,
                Err(rustls::Error::InvalidCertificate(
                    CertificateError::NotValidForName
                        | CertificateError::NotValidForNameContext { .. }
                ))
            ),
            "{name}:{port}: {refused:?}"
        );
    }
}

/// Under Azure Double's own cloud a vault created through the Resource Manager is named under the
/// name suffix, `<vault>.vault.<suffix>`, as its challenge resource `vault.<suffix>` is, so the
/// Key Vault listener serves it there and a token for Key Vault reaches its secrets.
#[test]
fn a_vault_created_through_resource_manager_is_named_under_the_name_suffix() {
    let state = StateHome::new("addressing-created-vault");
    let server = Server::start(
        &state,
        &[
            "--addressing",
            "named",
            "--name-suffix",
            "team.localhost",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://management.team.localhost:0",
            "--authority-origin",
            "https://localhost:0",
            "--graph-origin",
            "https://graph.team.localhost:0",
            "--key-vault-origin",
            "https://*.vault.team.localhost:0",
        ],
    );
    let (management, authority, key_vault) = (
        port_of(&server, "resourceManager"),
        port_of(&server, "authority"),
        port_of(&server, "keyVault"),
    );
    let trusts_root = client(&export_root(BIN, &state));
    import_signing_client(&server);
    let arm = token(&trusts_root, authority, RESOURCE_MANAGER_APPLICATION);
    let vault = token(&trusts_root, authority, VAULT_APPLICATION);

    let created = create_sample_vault(&trusts_root, "management.team.localhost", management, &arm);
    let uri = format!("https://sample-vault.vault.team.localhost:{key_vault}/");
    assert_eq!(created["properties"]["vaultUri"], uri, "{created}");

    let (status, head, _) = exchange_at(
        &trusts_root,
        "sample-vault.vault.team.localhost",
        key_vault,
        "/secrets/sample-secret?api-version=7.5",
    );
    assert_eq!(status, 401, "{head}");
    assert!(
        head.contains(&format!(
            r#"resource="https://vault.team.localhost:{key_vault}""#
        )),
        "the created vault challenges for vault.team.localhost: {head}"
    );
    let (status, head, body) = request_at(
        &trusts_root,
        "sample-vault.vault.team.localhost",
        key_vault,
        "PUT",
        "/secrets/sample-secret?api-version=7.5",
        &[
            ("Authorization", vault.as_str()),
            ("Content-Type", "application/json"),
        ],
        br#"{"value": "synthetic-value"}"#,
    );
    let body = String::from_utf8_lossy(&body);
    assert_eq!(status, 200, "{head}\n{body}");
    let secret: Value = serde_json::from_str(&body).expect("the stored secret");
    assert!(
        secret["id"]
            .as_str()
            .is_some_and(|id| id.starts_with(&format!("{uri}secrets/sample-secret/"))),
        "{secret}"
    );
}

/// Under Azure Double's own cloud a v1.0 token names `sts.<suffix>` as its issuer, as the v1.0
/// metadata publishes it, never the public cloud's `sts.windows.net`, and Resource Manager and Key
/// Vault accept it.
#[test]
fn a_version_one_token_names_the_own_clouds_issuer() {
    let state = StateHome::new("addressing-own-issuer");
    let server = own_cloud(&state);
    let (management, authority, key_vault) = (
        port_of(&server, "resourceManager"),
        port_of(&server, "authority"),
        port_of(&server, "keyVault"),
    );
    let trusts_root = client(&export_root(BIN, &state));
    import_own_cloud_tenant(&server);
    let issuer = format!("https://sts.team.localhost/{TENANT}/");
    let metadata = published(get_at(
        &trusts_root,
        "localhost",
        authority,
        &format!("/{TENANT}/.well-known/openid-configuration"),
    ));
    assert_eq!(metadata["issuer"], issuer, "{metadata}");

    let arm = token(&trusts_root, authority, RESOURCE_MANAGER_APPLICATION);
    let vault = token(&trusts_root, authority, VAULT_APPLICATION);
    for bearer in [&arm, &vault] {
        let claims = claims(bearer);
        assert_eq!(claims["ver"], "1.0", "{claims}");
        assert_eq!(claims["iss"], issuer, "{claims}");
    }
    create_sample_vault(&trusts_root, "management.team.localhost", management, &arm);
    let (status, head, body) = request_at(
        &trusts_root,
        "sample-vault.vault.team.localhost",
        key_vault,
        "PUT",
        "/secrets/sample-secret?api-version=7.5",
        &[
            ("Authorization", vault.as_str()),
            ("Content-Type", "application/json"),
        ],
        br#"{"value": "synthetic-value"}"#,
    );
    assert_eq!(status, 200, "{head}\n{}", String::from_utf8_lossy(&body));
}

/// Under Azure Double's own cloud a delegated scope without a resource identifier, such as
/// `User.Read`, asks Microsoft Graph at `graph.<suffix>`, the cloud's Graph resource ID, never the
/// public `graph.microsoft.com`, and Graph accepts the token.
#[test]
fn a_scope_without_a_resource_asks_the_own_clouds_graph() {
    let state = StateHome::new("addressing-own-graph-scope");
    let server = own_cloud(&state);
    let (authority, graph) = (port_of(&server, "authority"), port_of(&server, "graph"));
    let trusts_root = client(&export_root(BIN, &state));
    import_own_cloud_tenant(&server);

    let delegated = delegated_token(&trusts_root, authority, "openid User.Read");
    let claims = claims(&delegated);
    assert_eq!(claims["aud"], "https://graph.team.localhost", "{claims}");
    assert_eq!(
        claims["iss"],
        format!("https://sts.team.localhost/{TENANT}/"),
        "{claims}"
    );
    let (status, head, body) = request_at(
        &trusts_root,
        "graph.team.localhost",
        graph,
        "GET",
        "/v1.0/me",
        &[("Authorization", delegated.as_str())],
        b"",
    );
    let body = String::from_utf8_lossy(&body);
    assert_eq!(status, 200, "{head}\n{body}");
    let me: Value = serde_json::from_str(&body).expect("the signed-in user");
    assert_eq!(me["id"], USER, "{me}");
}

/// A vault created through the Resource Manager is served at `<vault>.vault.<suffix>` on the Key
/// Vault listener whatever its origin names, so that listener's leaf from the installation root
/// covers `*.vault.<suffix>` even when the origin is a concrete name such as `localhost`, and a
/// client that trusts only the root reaches the vault's `vaultUri`.
#[test]
fn a_created_vault_is_certified_on_a_key_vault_listener_with_a_concrete_origin() {
    let state = StateHome::new("addressing-concrete-key-vault");
    for (addressing, suffix, key_vault_origin) in [
        (&[][..], "azure-double.localhost", "https://localhost:0"),
        (
            &["--addressing", "named", "--name-suffix", "team.localhost"][..],
            "team.localhost",
            "https://localhost:0",
        ),
        (
            &["--addressing", "named", "--name-suffix", "team.localhost"][..],
            "team.localhost",
            "https://vault.team.localhost:0",
        ),
    ] {
        let mut args = addressing.to_vec();
        args.extend([
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
            "--authority-origin",
            "https://localhost:0",
            "--graph-port",
            "0",
            "--key-vault-origin",
            key_vault_origin,
        ]);
        let server = Server::start(&state, &args);
        let (management, authority, key_vault) = (
            port_of(&server, "resourceManager"),
            port_of(&server, "authority"),
            port_of(&server, "keyVault"),
        );
        let trusts_root = client(&export_root(BIN, &state));
        import_signing_client(&server);
        let arm = token(&trusts_root, authority, RESOURCE_MANAGER_APPLICATION);

        let created = create_sample_vault(&trusts_root, "localhost", management, &arm);
        let host = format!("sample-vault.vault.{suffix}");
        assert_eq!(
            created["properties"]["vaultUri"],
            format!("https://{host}:{key_vault}/"),
            "{key_vault_origin} under {suffix}: {created}"
        );
        handshake_at(&trusts_root, &host, key_vault)
            .unwrap_or_else(|error| panic!("{host}:{key_vault} with {key_vault_origin}: {error}"));
        let (status, head, _) = exchange_at(
            &trusts_root,
            &host,
            key_vault,
            "/secrets/sample-secret?api-version=7.5",
        );
        assert_eq!(status, 401, "{key_vault_origin} under {suffix}: {head}");
    }
}

/// `cloud settings` reports a vault host suffix only where the provider creates vaults: a vault
/// created there reports a `vaultUri` under that suffix, and the Key Vault listener serves that
/// name. A wildcard Key Vault origin under another name, such as `*.keys.azure-double.localhost`, serves only
/// the configured vault, so settings reports no suffix for created vaults, keeps the suffix a
/// client registers, and the provider refuses to create a vault.
#[test]
fn settings_report_a_vault_host_suffix_only_where_a_created_vault_is_served() {
    let state = StateHome::new("addressing-settings-vault-suffix");
    for (key_vault_origin, creates) in [
        ("https://localhost:0", true),
        ("https://*.vault.azure-double.localhost:0", true),
        ("https://*.keys.azure-double.localhost:0", false),
    ] {
        let server = Server::start(
            &state,
            &[
                "--portal-port",
                "0",
                "--resource-manager-origin",
                "https://localhost:0",
                "--authority-origin",
                "https://localhost:0",
                "--graph-port",
                "0",
                "--key-vault-origin",
                key_vault_origin,
            ],
        );
        let (management, authority, key_vault) = (
            port_of(&server, "resourceManager"),
            port_of(&server, "authority"),
            port_of(&server, "keyVault"),
        );
        let portal = server.ready["endpoints"]["portal"]
            .as_str()
            .expect("a portal");
        let (name, value) = state.variable();
        let (status, printed, error) = Child::spawn(
            unseeded::command(BIN)
                .args(["cloud", "settings", "--portal", portal, "--output", "json"])
                .env(name, value),
        )
        .exit_within(HANG_LIMIT);
        assert!(status.success(), "{key_vault_origin}: {error}");
        let settings: Value = serde_json::from_str(&printed).expect("the settings");
        let trusts_root = client(&export_root(BIN, &state));
        import_signing_client(&server);
        let arm = token(&trusts_root, authority, RESOURCE_MANAGER_APPLICATION);
        if creates {
            let suffix = settings["vaultHostSuffix"]
                .as_str()
                .unwrap_or_else(|| panic!("{key_vault_origin}: a vault host suffix: {settings}"));
            assert_eq!(suffix, format!("vault.azure-double.localhost:{key_vault}"));
            let created = create_sample_vault(&trusts_root, "localhost", management, &arm);
            assert_eq!(
                created["properties"]["vaultUri"],
                format!("https://sample-vault.{suffix}/"),
                "{key_vault_origin}: {created}"
            );
            let (status, head, _) = exchange_at(
                &trusts_root,
                "sample-vault.vault.azure-double.localhost",
                key_vault,
                "/secrets/sample-secret?api-version=7.5",
            );
            assert_eq!(status, 401, "{key_vault_origin}: the vault answers: {head}");
        } else {
            assert_eq!(
                settings["vaultHostSuffix"],
                Value::Null,
                "{key_vault_origin}: {settings}"
            );
            assert_eq!(
                settings["cloud"]["keyVaultDnsSuffix"],
                format!("keys.azure-double.localhost:{key_vault}"),
                "{key_vault_origin}: a client still registers the configured vault's suffix"
            );
            let (name, value) = state.variable();
            let (_, text, _) = Child::spawn(
                unseeded::command(BIN)
                    .args(["cloud", "settings", "--portal", portal])
                    .env(name, value),
            )
            .exit_within(HANG_LIMIT);
            assert!(
                text.contains("Vault host suffix: none.")
                    && text.contains("creating a vault through Resource Manager isn't available"),
                "{key_vault_origin}: {text}"
            );
            let (status, head, body) =
                put_sample_vault(&trusts_root, "localhost", management, &arm);
            assert_eq!(
                status,
                400,
                "{key_vault_origin}: {head}\n{}",
                String::from_utf8_lossy(&body)
            );
        }
    }
}

#[test]
fn certificate_names_lists_the_names_each_addressing_serves() {
    let output = run(&["certificate", "names"]);
    assert_eq!(stdout(&output), "localhost\n127.0.0.1\n::1\n");

    let output = run(&["certificate", "names", "--addressing", "named"]);
    assert_eq!(
        stdout(&output),
        "localhost\n127.0.0.1\n::1\nmanagement.azure-double.localhost\n\
         login.azure-double.localhost\ngraph.azure-double.localhost\n\
         *.vault.azure-double.localhost\n"
    );

    let output = run(&[
        "certificate",
        "names",
        "--addressing",
        "named",
        "--name-suffix",
        "other.localhost",
        "--output",
        "json",
    ]);
    let names: Value = serde_json::from_str(&stdout(&output)).expect("the names are JSON");
    assert_eq!(
        names,
        json!([
            "localhost",
            "127.0.0.1",
            "::1",
            "management.other.localhost",
            "login.other.localhost",
            "graph.other.localhost",
            "*.vault.other.localhost"
        ])
    );
}

#[test]
fn an_addressing_or_name_suffix_that_cant_be_served_is_refused() {
    let ports = [
        "--portal-port",
        "0",
        "--resource-manager-port",
        "0",
        "--authority-port",
        "0",
        "--graph-port",
        "0",
        "--key-vault-port",
        "0",
    ];
    for (args, message) in [
        (
            vec!["--addressing", "nowhere"],
            "Invalid addressing \"nowhere\". Run 'azure-double start --help' for usage.\n",
        ),
        (
            vec!["--name-suffix", "other.localhost"],
            "--name-suffix needs --addressing named, since only Azure Double's own cloud names \
             its services under a suffix. Run 'azure-double start --help' for usage.\n",
        ),
        (
            vec!["--addressing", "named", "--name-suffix", "example.com"],
            "The name suffix 'example.com' must be a lowercase DNS name that ends in .localhost, \
             such as azure-double.localhost. Run 'azure-double start --help' for usage.\n",
        ),
    ] {
        let mut start = vec!["start"];
        start.extend(ports);
        start.extend(&args);
        let output = run(&start);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stderr, message, "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
    let output = run(&["certificate", "names", "--name-suffix", "other.localhost"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output
            .stderr
            .starts_with("--name-suffix needs --addressing named"),
        "{}",
        output.stderr
    );
}

/// Azure Double names every service it serves under the name suffix, or at `localhost`, so it
/// refuses an origin or a certificate name under `.localhost` but outside the suffix, and names
/// the one under the suffix to use instead.
#[test]
fn a_name_under_localhost_outside_the_name_suffix_is_refused() {
    for (args, message) in [
        (
            vec!["--graph-origin", "https://graph.localhost:0"],
            "The Microsoft Graph origin https://graph.localhost:0 must use localhost, 127.0.0.1, \
             or a name under azure-double.localhost, the name suffix. Use \
             https://graph.azure-double.localhost:0 instead.",
        ),
        (
            vec!["--key-vault-origin", "https://*.azure-double.localhost:0"],
            "The Key Vault origin https://*.azure-double.localhost:0 would cover every name \
             under azure-double.localhost, the name suffix, including the other services' \
             names. Use https://*.vault.azure-double.localhost:0 instead.",
        ),
        (
            vec![
                "--addressing",
                "named",
                "--name-suffix",
                "other.localhost",
                "--key-vault-origin",
                "https://*.other.localhost:0",
            ],
            "The Key Vault origin https://*.other.localhost:0 would cover every name under \
             other.localhost, the name suffix, including the other services' names. Use \
             https://*.vault.other.localhost:0 instead.",
        ),
        (
            vec!["--key-vault-origin", "https://*.vault.localhost:0"],
            "The Key Vault origin https://*.vault.localhost:0 must use localhost, 127.0.0.1, or a \
             name under azure-double.localhost, the name suffix. Use \
             https://*.vault.azure-double.localhost:0 instead.",
        ),
        (
            vec![
                "--addressing",
                "named",
                "--name-suffix",
                "other.localhost",
                "--graph-origin",
                "https://graph.azure-double.localhost:0",
            ],
            "The Microsoft Graph origin https://graph.azure-double.localhost:0 must use \
             localhost, 127.0.0.1, or a name under other.localhost, the name suffix. Use \
             https://graph.other.localhost:0 instead.",
        ),
        (
            vec![
                "--graph-origin",
                "https://localhost:0",
                "--host-certificate",
                "contoso.localhost=missing.pem,missing-key.pem",
            ],
            "--host-certificate name contoso.localhost must be localhost or a name under \
             azure-double.localhost, the name suffix. Use contoso.azure-double.localhost instead.",
        ),
        (
            vec![
                "--key-vault-origin",
                "https://*.vault.azure-double.localhost:0",
                "--host-certificate",
                "*.vault.localhost=missing.pem,missing-key.pem",
            ],
            "--host-certificate name *.vault.localhost must be localhost or a name under \
             azure-double.localhost, the name suffix. Use *.vault.azure-double.localhost instead.",
        ),
    ] {
        let mut start = vec!["start", "--portal-port", "0"];
        for (port, origin) in [
            ("--resource-manager-port", "--resource-manager-origin"),
            ("--authority-port", "--authority-origin"),
            ("--graph-port", "--graph-origin"),
            ("--key-vault-port", "--key-vault-origin"),
        ] {
            if !args.contains(&origin) {
                start.extend([port, "0"]);
            }
        }
        start.extend(&args);
        let output = run(&start);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(
            output.stderr,
            format!("{message} Run 'azure-double start --help' for usage.\n"),
            "{args:?}"
        );
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}

/// A TLS client that trusts only the installation root reaches `name` on `port`: the listener
/// presents a certificate for that name and answers over HTTP.
fn reaches(trusts_root: &Arc<ClientConfig>, name: &str, port: u16) {
    let (status, body) = get_at(trusts_root, name, port, "/");
    assert!(
        (200..600).contains(&status),
        "{name}:{port} answers: {status} {}",
        String::from_utf8_lossy(&body)
    );
}

/// Completes a TLS handshake for `name` with the listener on `port` of 127.0.0.1, as a client that
/// resolves `name` to loopback does, and returns the client's verdict on the listener's
/// certificate.
fn handshake_at(
    trusts_root: &Arc<ClientConfig>,
    name: &str,
    port: u16,
) -> Result<(), rustls::Error> {
    let server_name = ServerName::try_from(name.to_owned()).expect("a server name");
    let mut connection =
        ClientConnection::new(Arc::clone(trusts_root), server_name).expect("a client connection");
    let mut socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    socket
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    while connection.is_handshaking() {
        if let Err(error) = connection.complete_io(&mut socket) {
            return Err(error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<rustls::Error>())
                .cloned()
                .unwrap_or_else(|| panic!("{name}:{port}: the handshake failed in I/O: {error}")));
        }
    }
    Ok(())
}

/// Imports a tenant and configures the vault through `server`'s portal with the management
/// commands, naming it `vault_name`, the one name the vault answers under its wildcard origin.
/// The vault's authority must be at `localhost` or `127.0.0.1`, so it's the authority listener's
/// port at `localhost`; a request without a token never reaches it.
fn name_the_vault(server: &Server, vault_name: &str) {
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal address");
    let authority = "https://localhost:7402/";
    let tenant = json!({"organization": {"id": TENANT}}).to_string();
    stdout(&run(&[
        "tenant",
        "import",
        "--document",
        &tenant,
        "--portal",
        portal,
    ]));
    let vault = json!({
        "tenant": TENANT,
        "authority": authority,
        "vaultName": vault_name,
        "grants": {},
    })
    .to_string();
    stdout(&run(&[
        "key",
        "vault",
        "configure",
        "--document",
        &vault,
        "--portal",
        portal,
    ]));
}

/// Imports a tenant that owns one subscription, an application that signs in with a client
/// secret, and the Key Vault and Resource Manager service principals by their public application
/// identifiers, through `server`'s portal.
fn import_signing_client(server: &Server) {
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal address");
    let tenant = json!({
        "organization": {"id": TENANT, "displayName": "Synthetic Tenant"},
        "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "Synthetic Subscription"}],
        "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
            "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"}]}],
        "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
            {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION},
            {"id": "77777777-7777-4777-8777-777777777777", "appId": RESOURCE_MANAGER_APPLICATION}]
    })
    .to_string();
    stdout(&run(&[
        "tenant",
        "import",
        "--document",
        &tenant,
        "--portal",
        portal,
    ]));
}

/// Starts Azure Double's own cloud at `team.localhost` with every listener on a free port, and
/// the authority at `localhost`, where the token helpers reach it.
fn own_cloud(state: &StateHome) -> Server {
    Server::start(
        state,
        &[
            "--addressing",
            "named",
            "--name-suffix",
            "team.localhost",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://management.team.localhost:0",
            "--authority-origin",
            "https://localhost:0",
            "--graph-origin",
            "https://graph.team.localhost:0",
            "--key-vault-origin",
            "https://*.vault.team.localhost:0",
        ],
    )
}

/// Imports what [`import_signing_client`] imports, under Azure Double's own cloud at
/// `team.localhost`: a user who signs in with a password, the application's redirect URI, and the
/// Microsoft Graph service principal named by Graph's resource ID in that cloud, with consent for
/// the application to read the signed-in user.
fn import_own_cloud_tenant(server: &Server) {
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal address");
    let tenant = json!({
        "organization": {"id": TENANT, "displayName": "Synthetic Tenant",
            "verifiedDomains": [{"name": "contoso.example", "isDefault": true}]},
        "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "Synthetic Subscription"}],
        "users": [{"id": USER, "accountEnabled": true, "userType": "Member",
            "displayName": "Synthetic Member", "userPrincipalName": "member@contoso.example",
            "passwordProfile": {"password": PASSWORD}}],
        "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
            "web": {"redirectUris": [CALLBACK]},
            "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"}]}],
        "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
            {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION},
            {"id": "77777777-7777-4777-8777-777777777777", "appId": RESOURCE_MANAGER_APPLICATION},
            {"id": GRAPH_PRINCIPAL, "appId": "00000003-0000-0000-c000-000000000000",
                "servicePrincipalNames": ["https://graph.team.localhost"]}],
        "oauth2PermissionGrants": [{"id": "graph-consent", "clientId": PRINCIPAL,
            "resourceId": GRAPH_PRINCIPAL, "consentType": "AllPrincipals", "scope": "User.Read"}]
    })
    .to_string();
    stdout(&run(&[
        "tenant",
        "import",
        "--document",
        &tenant,
        "--portal",
        portal,
    ]));
}

/// A bearer header with a delegated token for `scopes`: the user [`import_own_cloud_tenant`]
/// imports signs in at the authority at `localhost:<authority>` with an authorization code and
/// PKCE, and the application redeems the code.
fn delegated_token(trusts_root: &Arc<ClientConfig>, authority: u16, scopes: &str) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, VERIFIER.as_bytes()));
    let path = format!(
        "/{TENANT}/oauth2/v2.0/authorize?{}",
        form(&[
            ("client_id", CLIENT),
            ("redirect_uri", CALLBACK),
            ("response_type", "code"),
            ("scope", scopes),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ])
    );
    let credentials = form(&[
        ("username", "member@contoso.example"),
        ("password", PASSWORD),
    ]);
    let urlencoded = [("Content-Type", "application/x-www-form-urlencoded")];
    let (status, head, body) = request_at(
        trusts_root,
        "localhost",
        authority,
        "POST",
        &path,
        &urlencoded,
        credentials.as_bytes(),
    );
    assert_eq!(status, 302, "{head}\n{}", String::from_utf8_lossy(&body));
    let location = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("location")
                .then(|| value.trim().to_owned())
        })
        .unwrap_or_else(|| panic!("a callback location: {head}"));
    let code = parameter(&location, "code");
    let redemption = form(&[
        ("grant_type", "authorization_code"),
        ("client_id", CLIENT),
        ("client_secret", SECRET),
        ("redirect_uri", CALLBACK),
        ("code", &code),
        ("code_verifier", VERIFIER),
    ]);
    let (status, head, body) = request_at(
        trusts_root,
        "localhost",
        authority,
        "POST",
        &format!("/{TENANT}/oauth2/v2.0/token"),
        &urlencoded,
        redemption.as_bytes(),
    );
    let body = String::from_utf8_lossy(&body);
    assert_eq!(status, 200, "{head}\n{body}");
    let body: Value = serde_json::from_str(&body).expect("a token response");
    let token = body["access_token"].as_str().expect("an access token");
    format!("Bearer {token}")
}

/// The claims of the token in a bearer header.
fn claims(bearer: &str) -> Value {
    let payload = bearer
        .strip_prefix("Bearer ")
        .and_then(|token| token.split('.').nth(1))
        .expect("a JWT");
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).expect("base64url"))
        .expect("JSON claims")
}

/// A bearer header with a client-credentials token for `resource` from the authority at
/// `localhost:<authority>`, signed in as the client [`import_signing_client`] imports.
fn token(trusts_root: &Arc<ClientConfig>, authority: u16, resource: &str) -> String {
    let form = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope={resource}%2F.default"
    );
    let (status, head, body) = request_at(
        trusts_root,
        "localhost",
        authority,
        "POST",
        &format!("/{TENANT}/oauth2/v2.0/token"),
        &[("Content-Type", "application/x-www-form-urlencoded")],
        form.as_bytes(),
    );
    let body = String::from_utf8_lossy(&body);
    assert_eq!(status, 200, "{head}\n{body}");
    let body: Value = serde_json::from_str(&body).expect("a token response");
    let token = body["access_token"].as_str().expect("an access token");
    format!("Bearer {token}")
}

/// Creates `sample-vault` through the Resource Manager at `host`, and returns the created vault.
fn create_sample_vault(
    trusts_root: &Arc<ClientConfig>,
    host: &str,
    management: u16,
    arm: &str,
) -> Value {
    let (status, head, body) = put_sample_vault(trusts_root, host, management, arm);
    let body = String::from_utf8_lossy(&body);
    assert_eq!(status, 201, "{head}\n{body}");
    serde_json::from_str(&body).expect("the created vault")
}

/// Asks the Resource Manager at `host`:`management` to create `sample-vault` with `arm`, and
/// returns the answer's status, head and body.
fn put_sample_vault(
    trusts_root: &Arc<ClientConfig>,
    host: &str,
    management: u16,
    arm: &str,
) -> (u16, String, Vec<u8>) {
    let document = json!({
        "location": "eastus",
        "properties": {
            "tenantId": TENANT,
            "sku": {"family": "A", "name": "standard"},
            "enableRbacAuthorization": false,
            "accessPolicies": [{"tenantId": TENANT, "objectId": PRINCIPAL,
                "permissions": {"secrets": ["all"]}}]
        }
    })
    .to_string();
    request_at(
        trusts_root,
        host,
        management,
        "PUT",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/sample-vault?api-version=2026-05-15"
        ),
        &[("Authorization", arm), ("Content-Type", "application/json")],
        document.as_bytes(),
    )
}

/// The port of the origin `server` reports for `endpoint`.
fn port_of(server: &Server, endpoint: &str) -> u16 {
    server.ready["endpoints"][endpoint]
        .as_str()
        .unwrap_or("")
        .trim_end_matches('/')
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .unwrap_or_else(|| panic!("{} reports the {endpoint} origin", server.ready))
}

fn published((status, body): (u16, Vec<u8>)) -> Value {
    let body = String::from_utf8_lossy(&body);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"))
}

/// How a command that ran to its end exited, and what it printed.
struct Output {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Output {
    let (status, stdout, stderr) =
        Child::spawn(unseeded::command(BIN).args(args)).exit_within(HANG_LIMIT);
    Output {
        status,
        stdout,
        stderr,
    }
}

fn stdout(output: &Output) -> String {
    assert!(output.status.success(), "{}", output.stderr);
    output.stdout.clone()
}

// Not `Instance`: these tests pass the exact `start` arguments, with no free port added.
/// A server started by a test with `--output json`, with the JSON object from its first line.
/// Dropping it kills and reaps the process, which frees its ports.
struct Server {
    _child: Child,
    ready: Value,
}

impl Server {
    fn start(state: &StateHome, args: &[&str]) -> Self {
        let (name, value) = state.variable();
        let mut child = Child::spawn(
            unseeded::command(BIN)
                .arg("start")
                .args(args)
                .args(["--output", "json"])
                .env(name, value),
        );
        let ready = child.ready();
        Self {
            _child: child,
            ready,
        }
    }
}
