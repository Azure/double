//! Runs the release workflow's validation selection with controlled GitHub API responses.
#[path = "support/scratch.rs"]
mod scratch;

use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::Scratch;
use serde_json::{Value, json};
use yaml_rust2::YamlLoader;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const METADATA: &str = r#"["cargo", "metadata", "--locked", "--format-version", "1"]"#;

fn successful_run() -> Value {
    json!({
        "id": 123,
        "head_sha": SHA,
        "head_branch": "main",
        "head_repository": {"full_name": "example/double"},
        "event": "push",
        "path": ".github/workflows/ci.yml",
        "status": "completed",
        "conclusion": "success"
    })
}

/// Runs the actual workflow step. Only curl is replaced; Bash and jq run as in Actions.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness supplies the workflow environment and scratch directories"
)]
fn selection(event: &str, response: &str, curl_status: u8) -> (String, String, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace");
    let source = fs::read_to_string(root.join(".github/workflows/release.yml"))
        .expect("the release workflow reads");
    let workflow = &YamlLoader::load_from_str(&source).expect("the workflow parses")[0];
    let files = &workflow["jobs"]["release-files"];
    let step = files["steps"]
        .as_vec()
        .expect("release-files has steps")
        .iter()
        .find(|step| step["id"].as_str() == Some("validation"))
        .expect("release-files selects validation");
    let scratch = Scratch::new("release-validation", event);
    fs::write(scratch.path("response"), response).expect("the response is written");
    let mut command = Command::new("bash");
    command
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", &scratch.0)
        .env("GITHUB_API_URL", "https://api.example.invalid")
        .env("GITHUB_REPOSITORY", "example/double")
        .env("GITHUB_OUTPUT", scratch.path("output"))
        .env("RESPONSE", scratch.path("response"))
        .env("REQUEST", scratch.path("request"))
        .env("CURL_STATUS", curl_status.to_string());
    for (name, value) in step["env"].as_hash().expect("the step has an environment") {
        let value = match value.as_str().expect("the environment value is text") {
            "${{ github.event_name }}" => event,
            "${{ needs.source.outputs.tested }}" => SHA,
            "${{ github.token }}" => "fictional-token",
            "${{ github.event.repository.default_branch }}" => "main",
            other => panic!("unexpected workflow input {other}"),
        };
        command.env(name.as_str().expect("an environment name"), value);
    }
    let script = format!(
        "curl() {{ printf '%s\\n' \"$@\" > \"$REQUEST\"; cat \"$RESPONSE\"; return \"$CURL_STATUS\"; }}\n{}",
        step["run"].as_str().expect("the step runs a script")
    );
    let output = command
        .args(["--noprofile", "--norc", "-eo", "pipefail", "-c", &script])
        .output()
        .expect("Bash runs");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{log}");
    let output = fs::read_to_string(scratch.path("output")).expect("the selection is written");
    assert_eq!(
        files["outputs"]["validation"].as_str(),
        Some("${{ steps.validation.outputs.command }}"),
        "the job must pass the selected command to the release"
    );
    assert_eq!(
        workflow["jobs"]["release"]["with"]["validate-command"].as_str(),
        Some("${{ needs.release-files.outputs.validation }}"),
        "the release must use the selected command"
    );
    assert_eq!(files["permissions"]["actions"].as_str(), Some("read"));
    let request = fs::read_to_string(scratch.path("request")).unwrap_or_default();
    (output, log, request)
}

#[test]
fn a_dispatch_reuses_successful_push_ci_for_its_exact_commit() {
    let response = json!({"workflow_runs": [successful_run()]}).to_string();
    let (output, log, request) = selection("workflow_dispatch", &response, 0);
    assert_eq!(output, format!("command={METADATA}\n"), "{log}");
    assert!(log.contains("123"), "{log}");
    for argument in [
        "--get",
        "--fail",
        "--max-time",
        "https://api.example.invalid/repos/example/double/actions/workflows/ci.yml/runs",
        &format!("head_sha={SHA}"),
        "branch=main",
        "event=push",
        "status=success",
        "per_page=1",
        "Authorization: Bearer fictional-token",
    ] {
        assert!(request.lines().any(|line| line == argument), "{request}");
    }
}

#[test]
fn a_dispatch_does_not_reuse_other_or_incomplete_ci() {
    for (field, value) in [
        (
            "head_sha",
            json!("abcdef0123456789abcdef0123456789abcdef01"),
        ),
        ("head_branch", json!("topic")),
        ("head_repository", json!({"full_name": "other/double"})),
        ("event", json!("pull_request")),
        ("path", json!(".github/workflows/samples.yml")),
        ("status", json!("in_progress")),
        ("conclusion", json!("failure")),
        ("conclusion", json!("cancelled")),
        ("conclusion", json!("skipped")),
        ("conclusion", Value::Null),
    ] {
        let mut run = successful_run();
        run[field] = value;
        let response = json!({"workflow_runs": [run]}).to_string();
        let (output, log, _) = selection("workflow_dispatch", &response, 0);
        assert_eq!(output, "command=\n", "{field}: {response}");
        assert!(log.contains("cargo xtask ci"), "{log}");
    }
}

#[test]
fn a_dispatch_falls_back_when_the_api_cannot_prove_success() {
    for (response, status) in [
        (r#"{"workflow_runs":[]}"#, 0),
        (r#"{"message":"API rate limit exceeded"}"#, 0),
        ("not JSON", 0),
        ("", 22),
        ("", 28),
    ] {
        let (output, log, _) = selection("workflow_dispatch", response, status);
        assert_eq!(output, "command=\n", "{response} {status}");
        assert!(log.contains("cargo xtask ci"), "{log}");
    }
    let response = json!({"workflow_runs": [successful_run()]}).to_string();
    assert_eq!(
        selection("workflow_dispatch", &response, 22).0,
        "command=\n"
    );
}

#[test]
fn a_channel_build_reuses_its_triggering_ci_without_an_api_lookup() {
    let (output, _, request) = selection("workflow_run", "", 22);
    assert_eq!(output, format!("command={METADATA}\n"));
    assert!(request.is_empty(), "{request}");
}
