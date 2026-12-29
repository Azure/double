//! Each workflow output schema accepts a passing step output, and each service-build schema
//! rejects each output its rules forbid.
#![cfg(test)]

use boon::{Compiler, Schemas};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::PathBuf};
use yaml_rust2::YamlLoader;

/// The repository root, two levels above this crate.
fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn workflows() -> PathBuf {
    repo().join("factory/workflows")
}

/// The fixtures for `workflow`.
fn fixtures(workflow: &str) -> PathBuf {
    repo().join("factory/fixtures/prompts").join(workflow)
}

/// A passing output from `file`, relative to `workflow`'s fixtures.
fn fixture_of(workflow: &str, file: &str) -> Value {
    serde_json::from_slice(&fs::read(fixtures(workflow).join(file)).unwrap()).unwrap()
}

/// A passing output from `file`, relative to the service-build fixtures.
fn fixture(file: &str) -> Value {
    fixture_of("service-build", file)
}

/// Validates `value` against `schema`, a file in `factory/workflows/schemas`.
fn validate(schema: &str, value: &Value) -> Result<(), String> {
    compiled_validator(schema)(value)
}

fn compiled_validator(schema: &str) -> impl Fn(&Value) -> Result<(), String> {
    let path = fs::canonicalize(workflows().join("schemas").join(schema)).unwrap();
    let mut schemas = Schemas::new();
    let mut compiler = Compiler::new();
    compiler.enable_format_assertions();
    let index = compiler
        .compile(path.to_str().unwrap(), &mut schemas)
        .unwrap_or_else(|error| panic!("{schema} doesn't compile: {error:#}"));
    move |value| {
        schemas
            .validate(value, index)
            .map_err(|error| format!("{error:#}"))
    }
}

fn accepted(schema: &str, value: &Value) {
    if let Err(error) = validate(schema, value) {
        panic!("{schema} rejected a passing output: {error}");
    }
}

fn rejected(schema: &str, value: &Value) {
    assert!(
        validate(schema, value).is_err(),
        "{schema} accepted an output its rules forbid: {value}"
    );
}

/// Each step in `workflow` that names an output schema, with that schema's file name.
fn step_schemas(workflow: &str) -> Vec<(String, String)> {
    let text = fs::read_to_string(workflows().join(format!("{workflow}.yaml"))).unwrap();
    let document = &YamlLoader::load_from_str(&text).unwrap()[0];
    document["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .filter_map(|step| {
            let schema = step["output_schema"].as_str()?;
            let file = schema.strip_prefix("schemas/").unwrap();
            Some((step["id"].as_str().unwrap().to_owned(), file.to_owned()))
        })
        .collect()
}

#[test]
fn every_schema_accepts_a_passing_output() {
    let mut covered = BTreeSet::from(["common.schema.json".to_owned()]);
    for workflow in [
        "service-build",
        "version-update",
        "official-integration",
        "pr-review",
        "review-triage",
    ] {
        for (step, schema) in step_schemas(workflow) {
            let file = format!("returned/{step}.json");
            if !fixtures(workflow).join(&file).exists() {
                continue;
            }
            accepted(&schema, &fixture_of(workflow, &file));
            covered.insert(schema);
        }
    }
    for (workflow, input, schema) in [
        ("service-build", "references", "references.schema.json"),
        ("version-update", "candidate", "version.schema.json"),
        ("official-integration", "decisions", "decisions.schema.json"),
        ("pr-review", "pull-request", "pull-request.schema.json"),
        ("review-triage", "waiting", "waiting.schema.json"),
    ] {
        let value = fixture_of(workflow, &format!("inputs/{input}.json"));
        accepted(schema, &value);
        covered.insert(schema.to_owned());
    }
    let bytes =
        fs::read(repo().join("factory/fixtures/workflows/app-input/inventory.json")).unwrap();
    accepted(
        "app-inventory.schema.json",
        &serde_json::from_slice(&bytes).unwrap(),
    );
    covered.insert("app-inventory.schema.json".to_owned());
    let registry = fs::read_to_string(repo().join("factory/protocols.yaml")).unwrap();
    accepted(
        "protocols.schema.json",
        &factory_schemas::yaml::parse(&registry).unwrap(),
    );
    covered.insert("protocols.schema.json".to_owned());

    let all: BTreeSet<String> = fs::read_dir(workflows().join("schemas"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(covered, all, "a schema has no passing output to check");
}

#[test]
fn inline_deployment_evidence_is_typed() {
    let wrapper = json!([{
        "resource_type": "Microsoft.Resources/deployments",
        "api_version": "2022-09-01",
        "path": "main.bicep",
        "pointer": "/resources/1",
        "mode": "Incremental",
        "depends_on": ["[subscriptionResourceId('Microsoft.Resources/resourceGroups', parameters('groupName'))]"]
    }]);
    let mut inventory = json!({
        "services": [], "observed": [], "unknowns": [], "provisioning_evidence": wrapper
    });
    accepted("app-inventory.schema.json", &inventory);
    inventory["provisioning_evidence"][0]["depends_on"][0] = json!({"evaluated": true});
    rejected("app-inventory.schema.json", &inventory);
}

#[test]
fn app_inventory_schema_accepts_only_reviewed_sdk_evidence() {
    let fixture = repo().join("factory/fixtures/workflows/app-input/inventory.json");
    let bytes = fs::read(fixture).expect("read source inventory fixture");
    let mut inventory: Value =
        serde_json::from_slice(&bytes).expect("parse source inventory fixture");
    accepted("app-inventory.schema.json", &inventory);
    inventory["observed"][0]["evidence"][0] =
        json!({"path": "main.bicep", "pointer": "/resources/0"});
    rejected("app-inventory.schema.json", &inventory);
}

#[test]
fn app_inventory_schema_checks_literal_resource_and_anchor() {
    let fixture = repo().join("factory/fixtures/workflows/app-input/inventory-with-bicep.json");
    let bytes = fs::read(fixture).expect("read resource inventory fixture");
    let inventory: Value =
        serde_json::from_slice(&bytes).expect("parse resource inventory fixture");
    let validate = compiled_validator("app-inventory.schema.json");
    validate(&inventory).expect("accept literal resource and anchor");
    for (field, invalid) in [
        ("resource_type", "Microsoft.KeyVault//vaults"),
        ("resource_type", "[parameters('type')]"),
        ("api_version", "2023/07/01"),
    ] {
        let mut changed = inventory.clone();
        changed["observed"][0]["target"][field] = json!(invalid);
        assert!(
            validate(&changed).is_err(),
            "accepted invalid {field}: {invalid}"
        );
    }
    for (field, invalid) in [
        ("path", ""),
        ("path", "   "),
        ("pointer", "resources/0"),
        ("pointer", "/resources/bad~2escape"),
    ] {
        let mut changed = inventory.clone();
        changed["observed"][0]["evidence"][0][field] = json!(invalid);
        assert!(
            validate(&changed).is_err(),
            "accepted invalid {field}: {invalid}"
        );
    }
}

#[test]
fn app_inventory_schema_rejects_zero_source_line() {
    let fixture = repo().join("factory/fixtures/workflows/app-input/inventory.json");
    let bytes = fs::read(fixture).expect("read app inventory fixture");
    let mut inventory: Value = serde_json::from_slice(&bytes).expect("parse app inventory fixture");
    inventory["observed"][0]["evidence"][0]["line"] = json!(0);
    rejected("app-inventory.schema.json", &inventory);
}

#[test]
fn official_implementation_needs_the_official_source() {
    let mut scope = fixture("returned/select-scope.json");
    scope["official_implementation"] = json!(true);
    rejected("scope.schema.json", &scope);

    scope["official"] = json!({
        "name": "Example emulator",
        "version": "1.0.0",
        "source": { "location": "https://example.com/emulator", "version": "1.0.0" }
    });
    accepted("scope.schema.json", &scope);
}

#[test]
fn scenario_review_needs_the_review() {
    let mut build = fixture("returned/build-the-fake.json");
    build["scenario_review"] = json!(true);
    rejected("build.schema.json", &build);

    build["review"] = json!({
        "scenarios": ["rg-delete"],
        "reason": "The locked status code differs from the contract.",
        "sources": ["https://example.com/contract#delete"]
    });
    accepted("build.schema.json", &build);
}

#[test]
fn evaluation_refuses_an_unlisted_field() {
    let mut evaluation = fixture("returned/check-and-repair.json");
    accepted("evaluation.schema.json", &evaluation);

    evaluation["unlisted"] = json!({});
    rejected("evaluation.schema.json", &evaluation);
}

#[test]
fn clients_and_sources_are_pinned() {
    let scope = fixture("returned/select-scope.json");

    let mut ranged = scope.clone();
    ranged["clients"][0]["version"] = json!(">=23.1");
    rejected("scope.schema.json", &ranged);

    let mut unpinned = scope;
    let source = unpinned["operations"][0]["source"].as_object_mut().unwrap();
    for field in ["version", "commit", "retrieved_on"] {
        source.remove(field);
    }
    rejected("scope.schema.json", &unpinned);
}
