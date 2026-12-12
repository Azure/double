//! Each service-build output schema accepts a passing step output and rejects each output its
//! rules forbid.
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

/// A passing output from `file`, relative to the service-build fixtures.
fn fixture(file: &str) -> Value {
    let path = repo()
        .join("factory/fixtures/prompts/service-build")
        .join(file);
    serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
}

/// Validates `value` against `schema`, a file in `factory/workflows/schemas`.
fn validate(schema: &str, value: &Value) -> Result<(), String> {
    let path = fs::canonicalize(workflows().join("schemas").join(schema)).unwrap();
    let mut schemas = Schemas::new();
    let mut compiler = Compiler::new();
    compiler.enable_format_assertions();
    let index = compiler
        .compile(path.to_str().unwrap(), &mut schemas)
        .unwrap_or_else(|error| panic!("{schema} doesn't compile: {error:#}"));
    schemas
        .validate(value, index)
        .map_err(|error| format!("{error:#}"))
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

/// Each step in the service-build workflow that names an output schema, with that schema's
/// file name.
fn step_schemas() -> Vec<(String, String)> {
    let text = fs::read_to_string(workflows().join("service-build.yaml")).unwrap();
    let workflow = &YamlLoader::load_from_str(&text).unwrap()[0];
    workflow["steps"]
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
    for (step, schema) in step_schemas() {
        let file = format!("returned/{step}.json");
        if !repo()
            .join("factory/fixtures/prompts/service-build")
            .join(&file)
            .exists()
        {
            continue;
        }
        accepted(&schema, &fixture(&file));
        covered.insert(schema);
    }
    accepted("references.schema.json", &fixture("inputs/references.json"));
    covered.insert("references.schema.json".to_owned());

    let all: BTreeSet<String> = fs::read_dir(workflows().join("schemas"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(covered, all, "a schema has no passing output to check");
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
fn evaluation_lists_no_faulty_examples() {
    let mut evaluation = fixture("returned/check-and-repair.json");
    accepted("evaluation.schema.json", &evaluation);

    evaluation["faulty_examples"] = json!({});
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
