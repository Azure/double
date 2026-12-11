//! Exercise both public output modes against the same evidence records.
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
    String::from_utf8(out.stdout).expect("UTF-8")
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
    for claim in ["complete", "azure_validated"] {
        let mut pack = inventory();
        pack["scenarios"][0][claim] = json!(true);
        rejected(&pack, claim);
    }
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
        row["implementation"] = json!("results/widget-state-change");
    }
    if index >= 2 {
        row["reference"] =
            json!({"case": row["case"], "result": "passed", "artifact": "runs/example-azure"});
        row["comparison"] = json!("results/widget-comparison");
    }
    if index >= 3 {
        row["released_client"] = json!({"name":"example-client", "version":"1.0", "result":"passed", "artifact":"runs/client"});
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
            Some(format!("| widget-{i} | {level} |").as_str())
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
        rejected(&json!({"scenarios": [row]}), "reference");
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
    rejected(&json!({"scenarios": [cell(0), cell(0)]}), "duplicate");
    let mut row = cell(0);
    row["case"]["id"] = json!("widget | passed");
    rejected(&json!({"scenarios": [row]}), "id");
}

#[test]
fn mismatched_client_release_is_not_a_pass_for_the_case() {
    let mut row = cell(3);
    row["released_client"]["version"] = json!("2.0");
    rejected(&json!({"scenarios": [row]}), "released_client");
}

#[test]
fn retrieved_source_needs_a_calendar_date() {
    for date in ["yesterday", "2025-02-29", "2024-13-01", "2024-02-00"] {
        let mut row = cell(0);
        row["case"]["source"] = json!({"location":"widget-contract.md", "license":"MIT", "content":"Widget names.", "retrieved_on":date});
        rejected(&json!({"scenarios": [row]}), "source");
    }
}
