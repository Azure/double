//! Exercise both public output modes against the same evidence records.
use boon::{Compiler, Schemas};
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn inventory() -> Value {
    serde_json::from_str(include_str!("../examples/inventory.json")).expect("valid example")
}

fn run(mode: &str, pack: &Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_factory-schemas"))
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start command");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(pack.to_string().as_bytes())
        .expect("write pack");
    child.wait_with_output().expect("read result")
}

fn rejected(pack: &Value, field: &str) {
    rejected_by_checker(pack, field);
    rejected_by_schema("pack.schema.json", pack);
}

// JSON Schema cannot compare a run snapshot, ID or location with a sibling value.
fn rejected_by_checker(pack: &Value, field: &str) {
    for mode in ["validate", "table"] {
        let out = run(mode, pack);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty(), "invalid pack produced output");
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(error.contains(field), "expected {field}, got {error}");
    }
}

fn output(mode: &str, pack: &Value) -> String {
    let out = run(mode, pack);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    check_schema("pack.schema.json", pack);
    if mode == "validate" {
        check_schema(
            "matrix.schema.json",
            &serde_json::from_str(&text).expect("matrix JSON"),
        );
    }
    text
}

fn check_schema(file: &str, value: &Value) {
    if let Err(error) = validate_schema(file, value) {
        panic!("{file}: {error}");
    }
}

fn rejected_by_schema(file: &str, value: &Value) {
    assert!(
        validate_schema(file, value).is_err(),
        "{file} accepted invalid data: {value}"
    );
}

fn validate_schema(file: &str, value: &Value) -> Result<(), String> {
    let mut schemas = Schemas::new();
    let mut compiler = Compiler::new();
    compiler.enable_format_assertions();
    let schema = compiler
        .compile(file, &mut schemas)
        .expect("compile checked-in schema");
    schemas
        .validate(value, schema)
        .map_err(|error| format!("{error:#}"))
}

#[test]
fn pack_rejects_unsourced_scenario() {
    let mut pack = inventory();
    pack["scenarios"][0]["case"]
        .as_object_mut()
        .expect("case")
        .remove("source");
    rejected(&pack, "source");
}

#[test]
fn pack_rejects_unvalidated_as_complete() {
    let mut row = cell(3);
    let source = row["case"]["source"]["location"].clone();
    row["implementation"]["artifact"] = source.clone();
    row["reference"]["artifact"] = source.clone();
    row["comparison"]["artifact"] = source.clone();
    row["released_client"]["artifact"] = source;
    rejected(&json!({"scenarios":[row]}), "source location");
}

#[test]
fn claims_are_outputs_not_inputs() {
    reject_extra_pack_fields();
    for (claim, value) in [
        ("complete", json!(true)),
        ("azure_validated", json!(true)),
        ("level", json!("implemented")),
    ] {
        let mut pack = inventory();
        pack["scenarios"][0][claim] = value;
        rejected(&pack, claim);
    }
    for field in ["implementation", "reference"] {
        let mut row = cell(2);
        row[field]["extra"] = json!(true);
        rejected(&json!({"scenarios":[row]}), "extra");
    }
}

fn reject_extra_pack_fields() {
    for pointer in ["", "/scenarios/0", "/scenarios/0/case"] {
        let mut pack = inventory();
        pack.pointer_mut(pointer).expect("fixture object")["extra"] = json!(true);
        rejected(&pack, "extra");
    }
    let mut pack = inventory();
    let source = &mut pack["scenarios"][0]["case"]["source"];
    source["retrieved_on"] = json!("2025-01-19");
    source["content"] = json!("A widget has a name.");
    rejected(&pack, "source");

    let mut pack = inventory();
    pack["scenarios"][0]["case"]["expected_result"] = json!({
        "status":"undetermined","investigation":"widget-errors",
        "conflicting_sources":[{"location":"other.md","license":"MIT","version":"2"}]
    });
    rejected_by_checker(
        &pack,
        "nonblank text, or an object with status undetermined or disputed and an investigation",
    );
    rejected_by_schema("pack.schema.json", &pack);
}

#[test]
fn validate_rejects_extra_arguments() {
    let out = Command::new(env!("CARGO_BIN_EXE_factory-schemas"))
        .args(["validate", "extra"])
        .output()
        .expect("run validate");
    assert!(!out.status.success());
    assert_eq!(out.stdout.as_slice(), b"");
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("usage: factory-schemas"));
}

const LEVELS: [&str; 4] = [
    "inventoried",
    "implemented",
    "reference-compared",
    "released-client passed",
];

fn cell(index: usize) -> Value {
    let mut row = inventory()["scenarios"][0].clone();
    row["case"]["id"] = json!(format!("widget-{index}"));
    if index >= 1 {
        row["implementation"] =
            json!({"result":"passed","artifact":"runs/local/widget-state-change.json"});
    }
    if index >= 2 {
        row["reference"] = json!({"case": row["case"], "result": "passed", "artifact": "runs/widget-run/reference.json", "run_id":"widget-run", "executed_on":"2025-01-19"});
        row["comparison"] =
            json!({"result":"passed","artifact":"runs/local/results/widget-comparison.json"});
    }
    if index >= 3 {
        row["released_client"] = json!({"name":"example-client", "version":"1.0", "result":"passed", "artifact":"runs/local/client.json"});
    }
    row
}

#[test]
fn matrix_distinguishes_evidence_levels() {
    let pack = json!({"scenarios": (0..4).map(cell).collect::<Vec<_>>()});
    let matrix: Value = serde_json::from_str(&output("validate", &pack)).expect("matrix JSON");
    let table = output("table", &pack);
    assert_eq!(matrix.as_array().expect("rows").len(), 4);
    assert_eq!(table.lines().count(), 6);
    for (i, level) in LEVELS.iter().enumerate() {
        assert_eq!(matrix[i]["scenario"], format!("widget-{i}"));
        assert_eq!(matrix[i]["level"], *level);
        assert_eq!(matrix[i]["azure_validated"], i >= 2);
        assert_eq!(matrix[i]["complete"], i == 3);
        assert_eq!(
            table.lines().nth(i + 2),
            Some(format!("| widget-{i} | {level} | — |").as_str())
        );
    }
}

#[test]
fn reference_reuse_requires_the_same_case_and_a_pass() {
    for field in [
        "id",
        "api_version",
        "conditions",
        "action",
        "expected_result",
        "comparison_rules",
        "initial_state",
    ] {
        let mut row = cell(2);
        row["reference"]["case"][field] = json!("different");
        rejected_by_checker(&json!({"scenarios": [row]}), "reference");
    }
    let mut row = cell(2);
    row["reference"]["result"] = json!("failed");
    rejected(&json!({"scenarios": [row]}), "reference");
}

#[test]
fn incomplete_evidence_does_not_promote_a_cell() {
    let mut row = cell(3);
    row["released_client"]["result"] = json!("failed");
    rejected(&json!({"scenarios": [row]}), "released_client");
    let mut row = cell(3);
    row.as_object_mut().expect("cell").remove("comparison");
    rejected(&json!({"scenarios": [row]}), "comparison");
    let mut row = cell(2);
    row.as_object_mut().expect("cell").remove("reference");
    rejected(&json!({"scenarios": [row]}), "reference");
}

#[test]
fn reference_without_local_implementation_does_not_imply_comparison() {
    let mut row = cell(2);
    for key in ["comparison", "implementation"] {
        row.as_object_mut().expect("cell").remove(key);
    }
    let matrix: Value =
        serde_json::from_str(&output("validate", &json!({"scenarios": [row]}))).expect("rows");
    assert_eq!(matrix[0]["azure_validated"], true);
    assert_eq!(matrix[0]["level"], "inventoried");
    assert_eq!(matrix[0]["complete"], false);
}

#[test]
fn unversioned_sources_require_retained_content_and_retrieval_date() {
    let mut row = cell(0);
    let source = &mut row["case"]["source"];
    source.as_object_mut().expect("source").remove("version");
    source["retrieved_on"] = json!("2025-01-19");
    rejected(&json!({"scenarios": [row]}), "source");
    row["case"]["source"]["content"] = json!("Reading a widget returns its name.");
    output("validate", &json!({"scenarios": [row]}));
}

#[test]
fn table_requires_unique_plain_scenario_ids() {
    rejected_by_checker(&json!({"scenarios": [cell(0), cell(0)]}), "duplicate");
    let mut row = cell(0);
    row["case"]["id"] = json!("widget | passed");
    rejected(&json!({"scenarios": [row]}), "id");
}

#[test]
fn mismatched_client_release_is_not_a_pass_for_the_case() {
    let mut row = cell(3);
    row["released_client"]["version"] = json!("2.0");
    rejected_by_checker(&json!({"scenarios": [row]}), "released_client");
}

#[test]
fn retrieved_source_needs_a_calendar_date() {
    for date in [
        "yesterday",
        "2025-02-29",
        "2024-13-01",
        "2024-02-00",
        "2025-1-1",
        "+025-01-01",
        "2025-01-01-02",
    ] {
        let mut row = cell(0);
        row["case"]["source"] = json!({"location":"widget-contract.md", "license":"MIT", "content":"Widget names.", "retrieved_on":date});
        rejected(&json!({"scenarios": [row]}), "source");
    }
}

#[test]
fn each_execution_needs_an_artifact_other_than_the_case_source() {
    for field in [
        "implementation",
        "comparison",
        "reference",
        "released_client",
    ] {
        let mut row = cell(3);
        row[field]["artifact"] = row["case"]["source"]["location"].clone();
        rejected(&json!({"scenarios":[row]}), "source location");
    }
}

#[test]
fn implementation_and_comparison_require_passing_results() {
    for field in ["implementation", "comparison"] {
        let mut row = cell(3);
        row[field]["result"] = json!("failed");
        rejected(&json!({"scenarios":[row]}), field);
        row[field] = json!("FAILED: status 404 != 200");
        rejected(&json!({"scenarios":[row]}), "expected");
    }
}

#[test]
fn local_spellings_of_the_same_document_are_not_run_artifacts() {
    for alias in [
        "./widget-contract.md",
        "results/../widget-contract.md",
        r"results\..\widget-contract.md",
        "widget-contract.md#reference",
    ] {
        let mut row = cell(3);
        row["reference"]["artifact"] = json!(alias);
        rejected(&json!({"scenarios":[row]}), "source location");
    }
}

#[test]
fn reference_identifies_a_dated_execution() {
    for field in ["run_id", "executed_on"] {
        let mut row = cell(2);
        row["reference"].as_object_mut().expect("run").remove(field);
        rejected(&json!({"scenarios":[row]}), field);
    }
    let mut row = cell(2);
    row["reference"]["executed_on"] = json!("yesterday");
    rejected(&json!({"scenarios":[row]}), "YYYY-MM-DD");
}

#[test]
fn errors_use_display_not_debug() {
    rejected_by_schema("pack.schema.json", &json!({}));
    let out = run("validate", &json!({}));
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("missing field `scenarios`"));
}

#[test]
fn positive_negative_and_state_transition_kinds_survive_validation() {
    for kind in ["positive", "negative", "state-transition"] {
        let mut row = cell(0);
        row["case"]["kind"] = json!(kind);
        let matrix: Value =
            serde_json::from_str(&output("validate", &json!({"scenarios":[row]}))).expect("rows");
        assert_eq!(matrix[0]["evidence"]["case"]["kind"], kind);
    }
    let mut row = cell(0);
    row["case"]["kind"] = json!("unknown");
    rejected(&json!({"scenarios":[row]}), "unknown");
}

#[test]
fn unresolved_expectations_route_investigation_without_promotion() {
    for status in ["undetermined", "disputed"] {
        let mut row = cell(0);
        let mut expectation = json!({"status":status,"investigation":"widget-errors"});
        if status == "disputed" {
            expectation["conflicting_sources"] =
                json!([{"location":"other.md","license":"MIT","version":"2"}]);
        }
        row["case"]["expected_result"] = expectation;
        let pack = json!({"scenarios":[row]});
        let matrix: Value = serde_json::from_str(&output("validate", &pack)).expect("rows");
        assert_eq!(matrix[0]["level"], status);
        assert_eq!(matrix[0]["complete"], false);
        assert_eq!(matrix[0]["azure_validated"], false);
        assert_eq!(
            matrix[0]["evidence"]["case"]["expected_result"],
            row["case"]["expected_result"]
        );
        assert!(
            output("table", &pack)
                .lines()
                .any(|line| line == format!("| widget-0 | {status} | widget-errors |"))
        );
        row["implementation"] = cell(1)["implementation"].clone();
        rejected(&json!({"scenarios":[row]}), "unresolved");
    }
}

#[test]
fn disputes_need_a_distinct_conflicting_source() {
    let mut row = cell(0);
    row["case"]["expected_result"] =
        json!({"status":"disputed","investigation":"widget-errors","conflicting_sources":[]});
    rejected(&json!({"scenarios":[row]}), "conflicting_sources");
    row["case"]["expected_result"]["conflicting_sources"] = json!([row["case"]["source"]]);
    rejected_by_checker(&json!({"scenarios":[row]}), "conflicting_sources");
}

#[test]
fn investigation_rejects_table_separators_and_spaces() {
    for route in ["widget|errors", "widget errors"] {
        let mut row = cell(0);
        row["case"]["expected_result"] = json!({"status":"undetermined","investigation":route});
        rejected(&json!({"scenarios":[row]}), "investigation");
    }
}

#[test]
fn comparison_with_reference_still_requires_implementation() {
    let mut row = cell(2);
    row.as_object_mut().expect("row").remove("implementation");
    rejected(&json!({"scenarios":[row]}), "implementation");
}

#[test]
fn released_client_requires_a_case_client() {
    let mut row = cell(3);
    row["case"].as_object_mut().expect("case").remove("client");
    row["reference"]["case"] = row["case"].clone();
    rejected(&json!({"scenarios":[row]}), "released_client");
}

#[test]
fn whitespace_is_not_an_initial_state() {
    let mut row = cell(0);
    row["case"]["initial_state"] = json!(" \t\n ");
    rejected(&json!({"scenarios":[row]}), "nonblank");
}

#[test]
fn matrix_schema_rejects_wrong_level_and_validation_claims() {
    let mut rows: Vec<_> = (0..4).map(cell).collect();
    let mut disputed = cell(0);
    disputed["case"]["id"] = json!("widget-dispute");
    disputed["case"]["expected_result"] = json!({
        "status":"disputed","investigation":"widget-errors",
        "conflicting_sources":[{"location":"other.md","license":"MIT","version":"2"}]
    });
    rows.push(disputed);
    let pack = json!({"scenarios": rows});
    let matrix: Value = serde_json::from_str(&output("validate", &pack)).expect("matrix");
    for (index, field, value) in [
        (2, "level", json!("implemented")),
        (0, "level", json!("unknown")),
        (0, "azure_validated", json!(true)),
        (2, "azure_validated", json!(false)),
        (0, "complete", json!(true)),
        (3, "complete", json!(false)),
        (0, "investigation", json!("widget-errors")),
        (4, "level", json!("undetermined")),
        (1, "level", json!("inventoried")),
        (0, "level", json!("implemented")),
        (0, "extra", json!(true)),
    ] {
        let mut bad = matrix.clone();
        bad[index][field] = value;
        rejected_by_schema("matrix.schema.json", &bad);
    }
}

#[test]
fn documentation_aliases_cannot_be_reference_artifacts() {
    let web = "https://learn.microsoft.com/azure/widget";
    for (source, alias) in [
        (web, "https://learn.microsoft.com/azure/widget/"),
        (web, "https://learn.microsoft.com/azure/widget?view=rest"),
        (web, "https://LEARN.microsoft.com/azure/widget"),
        ("docs/widget.md", "Docs/Widget.md"),
        ("docs/widget.md", "docs/widget%2Emd"),
    ] {
        let mut row = cell(2);
        row["case"]["source"]["location"] = json!(source);
        row["reference"]["case"] = row["case"].clone();
        row["reference"]["artifact"] = json!(alias);
        rejected(&json!({"scenarios":[row]}), "artifact");
    }
}

#[test]
fn every_artifact_must_identify_a_retained_run_output() {
    for field in [
        "implementation",
        "reference",
        "comparison",
        "released_client",
    ] {
        for path in [
            "results/widget.json",
            "/runs/r/file",
            "C:/runs/r/file",
            "runs/../doc",
            "runs/-r/file",
            "runs/r/.doc",
            "runs/r/doc.",
            "RUNS/r/file",
            "runs/r/../doc",
            "runs/r/./doc",
            "runs/r//doc",
            "runs/r/",
            "runs/r",
            r"runs\r\file",
            "runs/r/file?query",
            "runs/r/file#fragment",
            "runs/r/%2Edoc",
        ] {
            let mut row = cell(3);
            row[field]["artifact"] = json!(path);
            rejected(&json!({"scenarios":[row]}), "artifact");
        }
    }
}

#[test]
fn a_run_output_cannot_also_be_the_case_source() {
    let mut row = cell(2);
    row["case"]["source"]["location"] = row["reference"]["artifact"].clone();
    row["reference"]["case"] = row["case"].clone();
    rejected_by_checker(&json!({"scenarios":[row]}), "source location");
}

#[test]
fn a_reference_identifies_its_own_run_output() {
    let mut row = cell(2);
    row["reference"]["artifact"] = json!("runs/other/reference.json");
    rejected_by_checker(&json!({"scenarios":[row]}), "run_id");
}

#[test]
fn shipped_packs_and_generated_matrices_match_their_schemas() {
    let mut count = 0;
    for entry in std::fs::read_dir("examples").expect("examples") {
        let path = entry.expect("entry").path();
        if path.extension().is_some_and(|ext| ext == "json") {
            let pack = serde_json::from_slice(&std::fs::read(path).expect("read pack"))
                .expect("pack JSON");
            output("validate", &pack);
            count += 1;
        }
    }
    assert!(count > 0);
}
