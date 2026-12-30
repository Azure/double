//! Runs the release workflow's validation selection with controlled GitHub API responses.
#[path = "support/scratch.rs"]
mod scratch;
#[path = "support/workflow_step.rs"]
mod workflow_step;

use scratch::Scratch;
use serde_json::{Value, json};
use workflow_step::{run_step, workflow};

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

/// Runs the step that selects the validation, and returns its output file, its log, and its request.
fn selection(event: &str, response: &str, curl_status: u8) -> (String, String, String) {
    let release = workflow(".github/workflows/release.yml");
    let files = &release["jobs"]["release-files"];
    let scratch = Scratch::new("release-validation", event);
    let run = run_step(
        &scratch,
        &scratch.0,
        files,
        "validation",
        &[
            ("${{ github.event_name }}", event),
            ("${{ needs.source.outputs.tested }}", SHA),
            ("${{ github.token }}", "fictional-token"),
            ("${{ github.event.repository.default_branch }}", "main"),
        ],
        Some((curl_status, response)),
    );
    assert!(run.passed, "{}", run.log);
    assert_eq!(
        files["outputs"]["validation"].as_str(),
        Some("${{ steps.validation.outputs.command }}"),
        "the job must pass the selected command to the release"
    );
    assert_eq!(
        release["jobs"]["release"]["with"]["validate-command"].as_str(),
        Some("${{ needs.release-files.outputs.validation }}"),
        "the release must use the selected command"
    );
    assert_eq!(files["permissions"]["actions"].as_str(), Some("read"));
    (run.output, run.log, run.request)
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
