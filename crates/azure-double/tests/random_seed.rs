//! `AZURE_DOUBLE_RANDOM_SEED` sets the seed that services draw generated identifiers from, so two
//! runs with one seed and the same requests in the same order give the same identifiers.

use std::ffi::OsStr;

use crate::support::instance;
use instance::{Answer, Instance};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const APPLICATION: &str = "33333333-3333-4333-8333-333333333333";

/// The seed an instance reports, and the identifiers it generates for one fixed list of requests,
/// each under the name of what generated it.
fn run(seed: Option<&str>) -> (String, Vec<(&'static str, String)>) {
    let variables: Vec<(&str, &OsStr)> = seed
        .iter()
        .map(|seed| ("AZURE_DOUBLE_RANDOM_SEED", OsStr::new(seed)))
        .collect();
    let server = Instance::start_with(BIN, &["--blob-port", "0", "--devops-port", "0"], &variables);
    let mut ids = Vec::new();

    let refused = server.send(
        "authority",
        "GET",
        "/unknown/v2.0/.well-known/openid-configuration",
        &[],
    );
    ids.push(("sign-in trace", text(&refused.json()["trace_id"])));
    ids.push((
        "sign-in correlation",
        text(&refused.json()["correlation_id"]),
    ));

    let graph = server.graph("GET", "/v1.0/users", None).json();
    ids.push(("Graph", text(&graph["error"]["innerError"]["request-id"])));

    let vault = server.send("keyVault", "GET", "/secrets/name?api-version=7.4", &[]);
    ids.push(("Key Vault", header(&vault, "x-ms-request-id")));

    let blob = server.send("blob", "GET", "/account/container", &[]);
    ids.push(("Storage", header(&blob, "x-ms-request-id")));

    let project = instance::send(
        server.port("devOps"),
        "POST",
        "/contoso/_apis/projects?api-version=7.1",
        &[
            (
                "Authorization",
                "Basic VnN0c0FnZW50OmF6dXJlLWRvdWJsZS1sb2NhbA==",
            ),
            ("Content-Type", "application/json"),
        ],
        json!({
            "name": "Fabrikam",
            "capabilities": {
                "versioncontrol": {"sourceControlType": "Git"},
                "processTemplate": {"templateTypeId": "6b724908-ef14-45cf-84f8-768b5384da45"},
            },
        })
        .to_string()
        .as_bytes(),
    );
    assert_eq!(project.status, 202, "{}", project.text());
    ids.push(("Azure DevOps", text(&project.json()["id"])));

    let document = json!({
        "organization": {"id": TENANT, "displayName": "Contoso"},
        "applications": [{
            "id": APPLICATION,
            "appId": "44444444-4444-4444-8444-444444444444",
            "displayName": "daemon",
        }],
    });
    let imported = server.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&json!({"document": document}).to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    let added = server.call(
        "POST",
        &format!("/api/management/tenants/{TENANT}/applications/{APPLICATION}/add-password"),
        None,
        Some("{}"),
    );
    ids.push(("directory", text(&added.json()["keyId"])));

    server.run_json(&[
        "fault", "set", "--name", "throttle", "--path", "/v1.0/me", "--count", "1",
    ]);
    let throttled = server.graph("GET", "/v1.0/me", None).json();
    ids.push((
        "fault rule",
        text(&throttled["error"]["innerError"]["request-id"]),
    ));

    (text(&server.ready["seed"]), ids)
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("text: {value}"))
        .to_owned()
}

fn header(answer: &Answer, name: &str) -> String {
    answer
        .header(name)
        .unwrap_or_else(|| panic!("{name}: {}", answer.text()))
        .to_owned()
}

#[test]
fn a_rerun_with_the_reported_seed_generates_the_same_identifiers() {
    let (seed, first) = run(None);
    let (reported, rerun) = run(Some(&seed));
    assert_eq!(reported, seed);
    assert_eq!(rerun, first);

    let (_, other) = run(Some(
        &seed
            .parse::<u64>()
            .expect("a seed")
            .wrapping_add(1)
            .to_string(),
    ));
    for ((service, id), (_, other)) in first.iter().zip(&other) {
        assert_ne!(id, other, "{service} follows the seed");
    }
}

/// An `AZURE_DOUBLE_RANDOM_SEED` that isn't a whole number stops `start`.
#[test]
fn an_invalid_random_seed_stops_start() {
    let (status, stdout, stderr) = crate::support::child::Child::spawn(
        instance::start_command(BIN, &[]).env("AZURE_DOUBLE_RANDOM_SEED", "0x2a"),
    )
    .exit_within(crate::support::child::HANG_LIMIT);

    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(stdout.is_empty(), "no ready line is printed");
    assert!(
        stderr.contains("AZURE_DOUBLE_RANDOM_SEED is 0x2a, which isn't a seed."),
        "{stderr}"
    );
}
