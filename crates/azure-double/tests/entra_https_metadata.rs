//! Runs the authority on an HTTPS origin with a port other than 443 and checks that every address
//! its metadata and instance discovery publish keeps that port, as a client that follows the
//! metadata reaches the listener only there.
//!
//! MSAL for Python 1.39.0 asks instance discovery about
//! `https://<host name><path>/oauth2/v2.0/authorize`, with the host name and without the port,
//! before it reads the metadata (`Authority._initialize_entra_authority` in `msal/authority.py`).
//! These checks follow the addresses the authority answers with, over TLS, trusting only the
//! installation root.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[expect(
    dead_code,
    reason = "these tests need only start and the management API"
)]
#[path = "support/instance.rs"]
mod instance;
#[path = "support/tls_client.rs"]
mod tls_client;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::sync::Arc;

use rustls::ClientConfig;
use serde_json::{Value, json};

use instance::Instance;
use tls_client::StateHome;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn every_metadata_address_keeps_the_https_origins_port() {
    let authority = Authority::start("metadata");
    let origin = authority.origin.as_str();

    let v2 = authority.get_json(&format!("/{TENANT}/v2.0/.well-known/openid-configuration"));
    for (field, path) in [
        ("issuer", "v2.0"),
        ("authorization_endpoint", "oauth2/v2.0/authorize"),
        ("token_endpoint", "oauth2/v2.0/token"),
        ("jwks_uri", "discovery/v2.0/keys"),
        ("end_session_endpoint", "oauth2/v2.0/logout"),
    ] {
        assert_eq!(
            v2[field],
            format!("{origin}{TENANT}/{path}"),
            "v2.0 {field}"
        );
    }
    assert_every_address_keeps_the_port(&v2, origin, &[]);

    // The v1.0 issuer names the global security token service, as the service's own v1.0
    // metadata does, so it is the one address that isn't the authority's.
    let v1 = authority.get_json(&format!("/{TENANT}/.well-known/openid-configuration"));
    for (field, path) in [
        ("authorization_endpoint", "oauth2/authorize"),
        ("token_endpoint", "oauth2/token"),
        ("jwks_uri", "discovery/keys"),
    ] {
        assert_eq!(
            v1[field],
            format!("{origin}{TENANT}/{path}"),
            "v1.0 {field}"
        );
    }
    assert_eq!(v1["issuer"], format!("https://sts.windows.net/{TENANT}/"));
    assert_every_address_keeps_the_port(&v1, origin, &["issuer"]);

    for alias in ["common", "organizations"] {
        let document =
            authority.get_json(&format!("/{alias}/v2.0/.well-known/openid-configuration"));
        assert_eq!(
            document["authorization_endpoint"],
            format!("{origin}{alias}/oauth2/v2.0/authorize"),
            "{alias}"
        );
        assert_every_address_keeps_the_port(&document, origin, &[]);
    }

    // The keys the metadata names are served at that address.
    let jwks = v2["jwks_uri"].as_str().expect("a jwks_uri");
    let keys = authority.get_json(&authority.path_of(jwks));
    assert!(
        keys["keys"].as_array().is_some_and(|keys| !keys.is_empty()),
        "{keys}"
    );
}

#[test]
fn instance_discovery_answers_with_the_https_origins_port() {
    let authority = Authority::start("instance");
    let origin = authority.origin.as_str();
    let with_port = format!("{origin}{TENANT}/oauth2/v2.0/authorize");
    // The address MSAL for Python 1.39.0 asks about: the host name, without the port.
    let without_port = format!("https://localhost/{TENANT}/oauth2/v2.0/authorize");
    for asked in [with_port.as_str(), without_port.as_str()] {
        let query = format!(
            "api-version=1.0&authorization_endpoint={}",
            asked.replace(':', "%3A").replace('/', "%2F")
        );
        let answer = authority.get_json(&format!("/common/discovery/instance?{query}"));
        let metadata = answer["tenant_discovery_endpoint"]
            .as_str()
            .unwrap_or_else(|| panic!("{asked}: {answer}"));
        assert_eq!(
            metadata,
            format!("{origin}{TENANT}/v2.0/.well-known/openid-configuration"),
            "{asked}"
        );
        assert_every_address_keeps_the_port(&answer, origin, &[]);
        let document = authority.get_json(&authority.path_of(metadata));
        assert_eq!(
            document["authorization_endpoint"], with_port,
            "{asked}: the metadata the discovery answer names"
        );
    }
}

/// Checks that each string in `document` that is an `http` or `https` address, other than the
/// fields in `exempt`, starts with `origin`.
fn assert_every_address_keeps_the_port(document: &Value, origin: &str, exempt: &[&str]) {
    let mut addresses = Vec::new();
    collect_addresses(document, "", &mut addresses);
    assert!(!addresses.is_empty(), "{document}");
    for (field, address) in addresses {
        if exempt.contains(&field.as_str()) {
            continue;
        }
        assert!(
            address.starts_with(origin),
            "{field} is {address}, not an address under {origin}"
        );
    }
}

fn collect_addresses(value: &Value, field: &str, addresses: &mut Vec<(String, String)>) {
    match value {
        Value::String(text) if text.starts_with("https://") || text.starts_with("http://") => {
            addresses.push((field.to_owned(), text.clone()));
        }
        Value::Array(items) => {
            for item in items {
                collect_addresses(item, field, addresses);
            }
        }
        Value::Object(fields) => {
            for (name, item) in fields {
                let path = if field.is_empty() {
                    name.clone()
                } else {
                    format!("{field}.{name}")
                };
                collect_addresses(item, &path, addresses);
            }
        }
        _ => {}
    }
}

/// An `azure-double start` whose authority serves `https://localhost` on a free port, with one
/// imported tenant, and a TLS client that trusts only its installation root.
struct Authority {
    /// The origin the startup line reports, such as `https://localhost:49152/`.
    origin: String,
    port: u16,
    client: Arc<ClientConfig>,
    _instance: Instance,
    _state: StateHome,
}

impl Authority {
    fn start(scenario: &str) -> Self {
        let state = StateHome::new(&format!("entra-https-metadata-{scenario}"));
        let instance = Instance::start_with(
            BIN,
            &["--authority-origin", "https://localhost:0"],
            &[state.variable()],
        );
        let origin = instance.endpoint("authority").to_owned();
        let port = origin
            .strip_prefix("https://localhost:")
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| !matches!(port, 0 | 443))
            .unwrap_or_else(|| panic!("{origin} is a localhost origin with its bound port"));
        // A tenant that holds nothing but itself.
        let body =
            json!({"document": {"organization": {"id": TENANT, "displayName": "Synthetic Tenant"}}})
                .to_string();
        let imported = instance.call("POST", "/api/management/tenants", None, Some(body.as_str()));
        assert_eq!(imported.status, 200, "{}", imported.text());
        let client = tls_client::client(&tls_client::export_root(BIN, &state));
        Self {
            origin,
            port,
            client,
            _instance: instance,
            _state: state,
        }
    }

    /// The path and query of `address`, which must be under the authority's origin.
    fn path_of(&self, address: &str) -> String {
        let rest = address
            .strip_prefix(&self.origin)
            .unwrap_or_else(|| panic!("{address} is under {}", self.origin));
        format!("/{rest}")
    }

    /// Sends `GET path` over TLS to the authority and returns the `200` response's JSON.
    fn get_json(&self, path: &str) -> Value {
        let (status, body) = tls_client::get(&self.client, self.port, path);
        let text = String::from_utf8_lossy(&body);
        assert_eq!(status, 200, "{path}: {text}");
        serde_json::from_slice(&body).unwrap_or_else(|error| panic!("{path}: {error}: {text}"))
    }
}
