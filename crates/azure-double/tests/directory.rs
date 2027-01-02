//! Runs `azure-double directory check` the way a person or a script does, on the tenant documents
//! that `azure-double tenant import` reads. The shared corpus,
//! `crates/azure-double-directory/tests/corpus.json`, lists documents the directory accepts and
//! refuses; the check must give the same answer as an import for each one, and name the field to
//! fix and the published reference it breaks.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use azure_double_directory::{Collection, Directory};
use serde_json::{Map, Value, json};

const TENANT_DOCUMENT: &str =
    "https://github.com/Azure/double/blob/main/docs/management.md#tenants";

static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(args)
        .output()
        .expect("azure-double starts")
}

/// A file in the temporary directory, removed when dropped.
struct TempFile(PathBuf);

impl TempFile {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(contents: &[u8]) -> Self {
        let sequence = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "azure-double-tenant-{}-{sequence}.json",
            std::process::id()
        ));
        fs::write(&path, contents).expect("the document is written");
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn check(contents: &[u8]) -> Output {
    let file = TempFile::new(contents);
    Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(["directory", "check"])
        .arg(&file.0)
        .output()
        .expect("azure-double starts")
}

fn directory_tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../azure-double-directory/tests")
}

fn read_json(path: &Path) -> Value {
    let text = fs::read_to_string(path).expect("the file is readable");
    serde_json::from_str(&text).expect("the file is JSON")
}

/// The seed with one corpus case's change: its `value` at its JSON `pointer`, where `""` replaces
/// the whole document. A case without a pointer is the seed itself.
fn changed(case: &Value) -> Value {
    let mut document = read_json(&directory_tests().join("seed/contoso.json"));
    let Some(pointer) = case["pointer"].as_str() else {
        return document;
    };
    let value = case["value"].clone();
    if pointer.is_empty() {
        return value;
    }
    let (parent, last) = pointer.rsplit_once('/').expect("a pointer");
    match document
        .pointer_mut(parent)
        .unwrap_or_else(|| panic!("{pointer} exists"))
    {
        Value::Object(object) => {
            object.insert(last.to_owned(), value);
        }
        Value::Array(array) => {
            array[last.parse::<usize>().expect("an index")] = value;
        }
        _ => panic!("{pointer} names a container"),
    }
    document
}

/// Every credential in a document: users' passwords and applications' client secrets.
fn credentials(document: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for user in document["users"].as_array().into_iter().flatten() {
        if let Some(password) = user["passwordProfile"]["password"].as_str() {
            found.push(password.to_owned());
        }
    }
    for application in document["applications"].as_array().into_iter().flatten() {
        for credential in application["passwordCredentials"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(secret) = credential["secretText"].as_str() {
                found.push(secret.to_owned());
            }
        }
    }
    found
}

fn object(document: &Value) -> &Map<String, Value> {
    document.as_object().expect("a JSON object")
}

#[test]
fn check_accepts_every_document_that_imports_and_counts_what_it_holds() {
    let corpus = read_json(&directory_tests().join("corpus.json"));
    for case in corpus["accepted"].as_array().expect("accepted cases") {
        let name = &case["case"];
        let document = changed(case);
        let tenant = Directory::new()
            .with_roles(azure_double_arm::is_role)
            .import(object(&document), None)
            .unwrap_or_else(|error| panic!("{name}: the import refuses it: {error}"));
        let output = check(&serde_json::to_vec(&document).expect("JSON"));

        assert_eq!(
            output.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stderr, b"", "{name}");
        let mut expected = json!({ "valid": true, "tenant": tenant.id() });
        for collection in &Collection::ALL[1..] {
            expected[collection.name()] = json!(tenant.resources(*collection).count());
        }
        let report: Value = serde_json::from_slice(&output.stdout).expect("the report is JSON");
        assert_eq!(report, expected, "{name}");
    }
}

#[test]
fn check_refuses_every_document_that_import_refuses_with_the_same_message() {
    let corpus = read_json(&directory_tests().join("corpus.json"));
    for case in corpus["refused"].as_array().expect("refused cases") {
        let name = &case["pointer"];
        let document = changed(case);
        let refusal = Directory::new()
            .with_roles(azure_double_arm::is_role)
            .import(object(&document), None)
            .expect_err("the import refuses it");
        let output = check(&serde_json::to_vec(&document).expect("JSON"));

        assert_eq!(output.status.code(), Some(1), "{name}");
        assert_eq!(output.stdout, b"", "{name}");
        let report: Value = serde_json::from_slice(&output.stderr).expect("the report is JSON");
        assert_eq!(
            report,
            json!({
                "valid": false,
                "errors": [{
                    "path": case["path"],
                    "message": refusal.message,
                    "doc": case["doc"],
                }],
            }),
            "{name}"
        );
        let error = String::from_utf8_lossy(&output.stderr);
        for credential in credentials(&document) {
            assert!(
                !error.contains(&credential),
                "{name}: the report repeats a credential: {error}"
            );
        }
    }
}

#[test]
fn check_reads_what_tenant_show_writes() {
    let seed = read_json(&directory_tests().join("seed/contoso.json"));
    let tenant = Directory::new()
        .with_roles(azure_double_arm::is_role)
        .import(object(&seed), None)
        .expect("the seed imports");
    let shown = Value::Object(tenant.document());
    let output = check(&serde_json::to_vec_pretty(&shown).expect("JSON"));

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("the report is JSON");
    assert_eq!(report["tenant"], tenant.id());
}

#[test]
fn check_reads_a_document_that_starts_with_a_byte_order_mark() {
    let mut contents = "\u{feff}".as_bytes().to_vec();
    contents.extend(fs::read(directory_tests().join("seed/contoso.json")).expect("the seed"));
    let output = check(&contents);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Checks that `directory check` refused a file with exit status 1 and exactly one error.
fn assert_refused(output: &Output, path: &str, message: &str) {
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let report: Value = serde_json::from_slice(&output.stderr).expect("the report is JSON");
    assert_eq!(
        report,
        json!({
            "valid": false,
            "errors": [{ "path": path, "message": message, "doc": TENANT_DOCUMENT }],
        })
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn check_reports_a_file_it_cannot_read() {
    let missing =
        std::env::temp_dir().join(format!("azure-double-missing-{}.json", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(["directory", "check"])
        .arg(&missing)
        .output()
        .expect("azure-double starts");

    assert_refused(
        &output,
        "file",
        "The file can't be read. Check that it exists and that you can read it.",
    );
}

#[test]
fn check_reports_where_json_breaks_without_echoing_it() {
    let output = check(br#"{"users": [{"passwordProfile": {"password": "Harness-Pass-1!""#);

    assert_refused(
        &output,
        "document",
        "isn't valid JSON: the first error is at line 1 column 61.",
    );
}

#[test]
fn check_wants_a_json_object() {
    let output = check(b"[]");

    assert_refused(
        &output,
        "document",
        "needs to be a JSON object: a tenant document, which tenant import reads.",
    );
}

#[test]
fn usage_errors_show_the_command_syntax() {
    for args in [
        &["directory"][..],
        &["directory", "check"],
        &["directory", "lint"],
        &["directory", "check", "a.json", "b.json"],
    ] {
        let output = run(args);

        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("azure-double directory check <file>"),
            "{:?}",
            output.stderr
        );
    }
}

#[test]
fn help_says_the_check_reads_a_tenant_document() {
    let root_help = run(&["--help"]);
    assert_eq!(root_help.status.code(), Some(0));
    // The summaries align to the longest group name, so compare the row's words, not its padding.
    let help = String::from_utf8_lossy(&root_help.stdout);
    assert!(
        help.lines()
            .any(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")
                == "directory Check a tenant document."),
        "{help}"
    );

    for args in [
        &["directory", "--help"][..],
        &["directory", "check", "--help"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert_eq!(output.stderr, b"", "{args:?}");
        let help = String::from_utf8_lossy(&output.stdout);
        assert!(help.contains("Usage: azure-double directory"), "{help}");
        assert!(
            help.contains("check <file>  Check a tenant document, as tenant import reads it."),
            "{help}"
        );
    }
}
