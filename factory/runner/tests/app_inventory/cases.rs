use serde_json::{Value, json};
use std::{
    env, fs,
    os::unix::fs::symlink,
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
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(name: &str) -> Self {
        let root = env::temp_dir().join(format!("factory-sdk-inventory-{name}-{}", process::id()));
        fs::create_dir(&root).expect("create synthetic application directory");
        let app = Self(root);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/workflows/app-input");
        for file in [
            "main.bicep",
            "DocumentStore.cs",
            "app.json",
            "inventory.json",
            "app-with-bicep.json",
            "inventory-with-bicep.json",
        ] {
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

    fn compiler(&self, template: &Value) {
        fs::write(self.0.join("template.json"), template.to_string()).expect("write test template");
        symlink(
            env::current_exe().expect("find the inventory test executable"),
            self.0.join("bicep"),
        )
        .expect("link the synthetic compiler stand-in");
    }

    fn check(&self, inventory: &Value) -> Output {
        fs::write(self.0.join("checked.json"), inventory.to_string())
            .expect("write test inventory");
        self.command(&["check-inventory", "checked.json"])
    }
}

pub(super) fn direct_inventory_and_check_use_the_same_contract() {
    let app = App::new("direct");
    app.compiler(&json!({"resources": [
        {"type": "Microsoft.Storage/storageAccounts", "apiVersion": "2023-05-01"},
        {"type": "Microsoft.KeyVault/vaults", "apiVersion": "2023-07-01"}
    ]}));
    let result = app.command(&["inventory", "app-with-bicep.json"]);
    assert!(result.status.success(), "{result:?}");
    let actual: Value = serde_json::from_slice(&result.stdout).expect("parse direct inventory");
    assert_eq!(actual, app.read("inventory-with-bicep.json"));
    fs::write(app.0.join("actual.json"), result.stdout).expect("write direct inventory");
    let checked = app.command(&["check-inventory", "actual.json"]);
    assert!(checked.status.success(), "{checked:?}");
}

pub(super) fn ignored_only_excludes_inventory_tests() {
    let result = Command::new(env::current_exe().expect("find the inventory test executable"))
        .args([
            "--ignored",
            "--exact",
            "direct_inventory_and_check_use_the_same_contract",
        ])
        .env_remove("RUST_TEST_THREADS")
        .output()
        .expect("run the inventory test executable");
    assert!(result.status.success(), "{result:?}");
    let stdout = String::from_utf8(result.stdout).expect("read the inventory test result");
    assert!(
        stdout.lines().any(|line| line == "running 0 tests"),
        "{stdout}"
    );
}

pub(super) fn resource_intake_is_not_silently_ignored() {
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

pub(super) fn reviewed_source_inventory_matches_fixture_and_checks() {
    let app = App::new("source");
    let result = app.command(&["inventory", "app.json"]);
    assert!(result.status.success(), "{result:?}");
    let actual: Value = serde_json::from_slice(&result.stdout).expect("parse source inventory");
    assert_eq!(actual, app.read("inventory.json"));
    assert!(actual.get("provisioning_evidence").is_none());
    fs::write(app.0.join("actual.json"), result.stdout).expect("write source inventory");
    let checked = app.command(&["check-inventory", "actual.json"]);
    assert!(checked.status.success(), "{checked:?}");
    let plan = app.command(&["plan", "inventory.json", "decisions.json"]);
    assert_eq!(plan.status.code(), Some(1));
}

pub(super) fn reviewed_api_version_must_match_a_whole_token() {
    let app = App::new("version");
    let mut request = app.read("app.json");
    request["reviewed_sources"]
        .as_array_mut()
        .expect("reviewed_sources is an array")
        .push(json!("api.txt"));
    request["sdk_calls"][0]["api_version"] =
        json!({"path": "api.txt", "line": 1, "value": "2023-11-03"});
    app.write_request(&request);
    fs::write(app.0.join("api.txt"), "api=2023-11-03-preview\n").expect("write preview API anchor");
    let result = app.command(&["inventory", "app.json"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    fs::write(app.0.join("api.txt"), "api=2023-11-03\n").expect("write API anchor");
    let result = app.command(&["inventory", "app.json"]);
    assert!(result.status.success(), "{result:?}");
    let actual: Value = serde_json::from_slice(&result.stdout).expect("parse source inventory");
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

pub(super) fn inventory_rejects_empty_unknown_without_writing_output() {
    bad_unknown("empty-unknown", "");
}

pub(super) fn inventory_rejects_padded_unknown_without_writing_output() {
    bad_unknown("padded-unknown", " unresolved wire API ");
}

pub(super) fn checker_rejects_zero_source_line_without_writing_output() {
    let app = App::new("zero-line");
    let mut inventory = app.read("inventory.json");
    inventory["observed"][0]["evidence"][0]["line"] = json!(0);
    fs::write(app.0.join("zero.json"), inventory.to_string()).expect("write zero-line inventory");
    assert_rejected(
        &app.command(&["check-inventory", "zero.json"]),
        "inventory source evidence line must be at least 1",
    );
}

pub(super) fn checker_rejects_template_pointer_for_sdk_target_without_writing_output() {
    let app = App::new("sdk-pointer");
    let mut inventory = app.read("inventory.json");
    inventory["observed"][0]["evidence"][0] =
        json!({"path": "main.bicep", "pointer": "/resources/0"});
    fs::write(app.0.join("sdk-pointer.json"), inventory.to_string())
        .expect("write inventory with a template pointer on an SDK observation");
    assert_rejected(
        &app.command(&["check-inventory", "sdk-pointer.json"]),
        "inventory SDK evidence must cite a source line",
    );
}

pub(super) fn checker_requires_services_to_match_observed_targets() {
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

pub(super) fn checker_rejects_nonliteral_resource_evidence_without_output() {
    let app = App::new("literal-contract");
    let expected = app.read("inventory-with-bicep.json");
    for (field, invalid) in [
        ("resource_type", "Microsoft.KeyVault//vaults"),
        ("resource_type", "[parameters('type')]"),
        ("api_version", "[parameters('version')]"),
        ("api_version", "2023/07/01"),
    ] {
        let mut inventory = expected.clone();
        inventory["observed"][0]["target"][field] = json!(invalid);
        assert_rejected(
            &app.check(&inventory),
            "inventory resource requires an exact type and version",
        );
    }
    for (field, invalid) in [
        ("path", ""),
        ("path", "   "),
        ("pointer", "resources/0"),
        ("pointer", "/resources/bad~2escape"),
    ] {
        let mut inventory = expected.clone();
        inventory["observed"][0]["evidence"][0][field] = json!(invalid);
        let diagnostic = if field == "path" {
            "inventory evidence path must be nonempty"
        } else {
            "inventory template evidence must use a slash-prefixed JSON pointer"
        };
        assert_rejected(&app.check(&inventory), diagnostic);
    }
    let mut inventory = app.read("inventory.json");
    inventory["observed"][0]["evidence"][0]["path"] = json!("");
    assert_rejected(
        &app.check(&inventory),
        "inventory evidence path must be nonempty",
    );
}

pub(super) fn inline_and_symbolic_resources_keep_provisioning_separate() {
    let app = App::new("symbolic-module");
    let dependencies = json!([
        "[resourceId('Microsoft.Storage/storageAccounts', 'store')]",
        "raw"
    ]);
    app.compiler(&json!({"resources": {
        "module/name~demo": {
            "type": "Microsoft.Resources/deployments", "apiVersion": "2022-09-01",
            "dependsOn": dependencies,
            "properties": {"mode": "Incremental", "template": {"resources": [
                {"type": "Microsoft.KeyVault/vaults", "apiVersion": "2023-07-01"}
            ]}}
        },
        "dynamic": {"type": "[parameters('type')]", "apiVersion": "2023-07-01"},
        "extension": {"extension": "synthetic"},
        "remote": {"type": "Microsoft.Resources/deployments", "apiVersion": "2022-09-01",
                   "properties": {"templateLink": {"uri": "[parameters('template')]"}}}
    }}));
    let result = app.command(&["inventory", "app-with-bicep.json"]);
    assert!(result.status.success(), "{result:?}");
    let actual: Value = serde_json::from_slice(&result.stdout).expect("parse symbolic inventory");
    assert_eq!(
        actual["services"],
        json!(["Azure Blob Storage", "Microsoft.KeyVault"])
    );
    let child = json!({
        "target": {"kind": "resource", "resource_type": "Microsoft.KeyVault/vaults", "api_version": "2023-07-01"},
        "evidence": [{"path":"main.bicep", "pointer":"/resources/module~1name~0demo/properties/template/resources/0"}]
    });
    assert_eq!(actual["observed"][0], child);
    assert_eq!(
        actual["observed"].as_array().expect("observations").len(),
        3
    );
    let wrapper = json!([{
        "resource_type": "Microsoft.Resources/deployments", "api_version": "2022-09-01",
        "path": "main.bicep", "pointer": "/resources/module~1name~0demo", "mode": "Incremental",
        "depends_on": dependencies
    }]);
    assert_eq!(actual["provisioning_evidence"], wrapper);
    assert_eq!(
        actual["unknowns"],
        json!([
            "Unresolved resource type or API version at /resources/dynamic.",
            "Unresolved provider extension at /resources/extension.",
            "Unresolved linked deployment at /resources/remote."
        ])
    );
    assert!(app.check(&actual).status.success());
}

pub(super) fn existing_resource_requires_a_matching_reviewed_bicep_line() {
    let app = App::new("existing");
    app.compiler(&json!({"resources": []}));
    fs::write(
        app.0.join("main.bicep"),
        "param vaultName string\nresource vault 'Microsoft.KeyVault/vaults@2023-07-01' existing = { name: vaultName }\n",
    )
    .expect("write existing declaration");
    let mut request = app.read("app-with-bicep.json");
    request["existing_resources"] = json!([{
        "resource_type":"Microsoft.KeyVault/vaults","api_version":"2023-07-01","path":"main.bicep","line":2
    }]);
    app.write_request(&request);
    let result = app.command(&["inventory", "app.json"]);
    assert!(result.status.success(), "{result:?}");
    let actual: Value = serde_json::from_slice(&result.stdout).expect("parse existing inventory");
    let expected = json!({
        "target": {"kind": "resource", "resource_type": "Microsoft.KeyVault/vaults", "api_version": "2023-07-01"},
        "evidence": [{"path":"main.bicep", "line":2}]
    });
    assert_eq!(actual["observed"][0], expected);
    request["existing_resources"][0]["line"] = json!(1);
    app.write_request(&request);
    assert_rejected(
        &app.command(&["inventory", "app.json"]),
        "source evidence does not match the reviewed line 1",
    );
}
