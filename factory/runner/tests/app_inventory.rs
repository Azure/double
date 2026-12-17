//! Direct checks of the SDK-only inventory interface.
#![cfg(unix)]

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
};

struct App(PathBuf);

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl App {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("factory-sdk-inventory-{name}-{}", process::id()));
        fs::create_dir(&root).expect("create synthetic application directory");
        let app = Self(root);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/workflows/app-input");
        for file in ["DocumentStore.cs", "app.json", "inventory.json"] {
            fs::copy(fixture.join(file), app.0.join(file)).expect("copy synthetic app fixture");
        }
        app
    }

    fn command(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_app-input"))
            .current_dir(&self.0)
            .env("PATH", &self.0)
            .args(arguments)
            .output()
            .expect("run standalone app-input command")
    }

    fn read(&self, file: &str) -> Value {
        let bytes = fs::read(self.0.join(file)).expect("read synthetic JSON fixture");
        serde_json::from_slice(&bytes).expect("parse synthetic JSON fixture")
    }

    fn write_request(&self, request: &Value) {
        fs::write(self.0.join("app.json"), request.to_string())
            .expect("write synthetic app request");
    }
}

#[test]
fn reviewed_source_inventory_matches_fixture_and_checks() {
    let app = App::new("source");
    let result = app.command(&["inventory", "app.json"]);
    assert!(result.status.success(), "{result:?}");
    let actual: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(actual, app.read("inventory.json"));
    fs::write(app.0.join("actual.json"), result.stdout).unwrap();
    let checked = app.command(&["check-inventory", "actual.json"]);
    assert!(checked.status.success(), "{checked:?}");
}

#[test]
fn resource_intake_is_not_silently_ignored() {
    let app = App::new("no-infrastructure");
    let original = app.read("app.json");
    for (field, value) in [
        ("bicep", json!("main.bicep")),
        ("compiled_bicep", json!({})),
    ] {
        let mut request = original.clone();
        request[field] = value;
        app.write_request(&request);
        let result = app.command(&["inventory", "app.json"]);
        assert_eq!(result.status.code(), Some(1), "{field}: {result:?}");
        assert!(result.stdout.is_empty(), "{field}: {result:?}");
    }
}

#[test]
fn reviewed_api_version_must_match_a_whole_token() {
    let app = App::new("version");
    let mut request = app.read("app.json");
    request["reviewed_sources"]
        .as_array_mut()
        .unwrap()
        .push(json!("api.txt"));
    request["sdk_calls"][0]["api_version"] =
        json!({"path": "api.txt", "line": 1, "value": "2023-11-03"});
    app.write_request(&request);
    fs::write(app.0.join("api.txt"), "api=2023-11-03-preview\n").unwrap();
    let result = app.command(&["inventory", "app.json"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    fs::write(app.0.join("api.txt"), "api=2023-11-03\n").unwrap();
    let result = app.command(&["inventory", "app.json"]);
    assert!(result.status.success(), "{result:?}");
    let actual: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(actual["observed"][1]["target"]["api_version"], "2023-11-03");
    assert_eq!(actual["observed"][1]["evidence"][1]["path"], "api.txt");
}

fn assert_rejected(result: &Output, diagnostic: &str) {
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        format!("app-input: {diagnostic}\n")
    );
}

fn bad_unknown(name: &str, unknown: &str) {
    let app = App::new(name);
    let mut request = app.read("app.json");
    request["unknowns"] = json!([unknown]);
    app.write_request(&request);
    assert_rejected(
        &app.command(&["inventory", "app.json"]),
        "inventory unknowns must be nonempty text without surrounding whitespace",
    );
}

#[test]
fn inventory_rejects_empty_unknown_without_writing_output() {
    bad_unknown("empty-unknown", "");
}

#[test]
fn inventory_rejects_padded_unknown_without_writing_output() {
    bad_unknown("padded-unknown", " unresolved wire API ");
}

#[test]
fn checker_rejects_zero_source_line_without_writing_output() {
    let app = App::new("zero-line");
    let mut inventory = app.read("inventory.json");
    inventory["observed"][0]["evidence"][0]["line"] = json!(0);
    fs::write(app.0.join("zero.json"), inventory.to_string()).expect("write zero-line inventory");
    assert_rejected(
        &app.command(&["check-inventory", "zero.json"]),
        "inventory source evidence line must be at least 1",
    );
}

#[test]
fn checker_requires_services_to_match_observed_targets() {
    let app = App::new("service-list");
    let mut inventory = app.read("inventory.json");
    for services in [json!([]), json!(["Azure Blob Storage", "Unobserved SDK"])] {
        inventory["services"] = services;
        fs::write(app.0.join("services.json"), inventory.to_string())
            .expect("write inventory with mismatched services");
        assert_rejected(
            &app.command(&["check-inventory", "services.json"]),
            "inventory must contain unique targets with evidence and matching services",
        );
    }
}
