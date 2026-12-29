//! The `devops scenario import` command, which only creates fixtures: importing the same document
//! again changes nothing, and a changed one at the same IDs is refused without a version to send.
//! An invalid document stores nothing, and refused writes leave an imported pull request alone.

use std::path::Path;

use serde_json::{Value, json};

use crate::devops_agents::{Organization, PAT};
use crate::devops_pipelines::project;
use crate::support::instance::{Answer, Instance};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const REPOSITORY: &str = "20000000-0000-4000-8000-000000000001";
const REVIEWER: &str = "30000000-0000-4000-8000-000000000001";

/// The sample document, which seeds pull request 42 with three reviewers.
fn sample() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/clients/azure-devops/review-scenario.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the sample scenario is readable"))
        .expect("the sample scenario is JSON")
}

/// Imports `scenario` through the management API into `target`, an organization and a project ID.
fn import(instance: &Instance, target: &str, scenario: &Value) -> Answer {
    instance.call(
        "POST",
        &format!("/api/management/devops/scenarios/{target}"),
        None,
        Some(&json!({ "scenario": scenario }).to_string()),
    )
}

#[track_caller]
fn assert_refused(answer: &Answer, status: u16, code: &str, message: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    assert_eq!(
        answer.json(),
        json!({"error": {"code": code, "message": message}})
    );
}

#[test]
fn a_scenario_imports_again_unchanged_and_refuses_a_change() {
    let organization = Organization::start();
    let project = project(&organization);
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "devops-scenario-{}-{}.json",
        std::process::id(),
        organization.instance.port("portal")
    ));
    let mut scenario = sample();
    let scenario_path = path.to_str().expect("a UTF-8 path");
    let import = [
        "devops",
        "scenario",
        "import",
        "--organization",
        "contoso",
        "--project-id",
        &project,
        "--scenario",
        scenario_path,
    ];
    std::fs::write(&path, scenario.to_string()).expect("the scenario is written");
    let imported = organization.instance.run_json(&import);
    assert_eq!(imported["pullRequestId"], json!(42), "{imported}");
    assert_eq!(organization.instance.run_json(&import), imported);

    scenario["pullRequest"]["title"] = json!("Rewrite the release checklist");
    std::fs::write(&path, scenario.to_string()).expect("the scenario is written");
    let output = organization.instance.run(&import);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.starts_with("FixtureAlreadyExists: ")
            && stderr.contains("already holds a different local PR fixture"),
        "{stderr}"
    );
    assert!(!stderr.contains("if-match"), "{stderr}");

    let output = organization
        .instance
        .run(&[&import[..], &["--if-match", "1"]].concat());
    assert_ne!(output.status.code(), Some(0), "--if-match was accepted");
    let shown = organization.instance.run_json(&[
        "devops",
        "scenario",
        "show",
        "--organization",
        "contoso",
        "--project-id",
        &project,
        "--repository-id",
        REPOSITORY,
        "--pull-request-id",
        "42",
    ]);
    assert_eq!(
        shown["scenario"]["pullRequest"]["title"], "Improve the release checklist",
        "{shown}"
    );
    std::fs::remove_file(&path).expect("the scenario is removed");
}

#[test]
fn an_import_needs_a_url_safe_organization_and_an_existing_project() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let project = project(&organization);

    assert_refused(
        &import(instance, &format!("contoso%20team/{project}"), &sample()),
        400,
        "InvalidInput",
        "The local organization must be one URL-safe segment of letters, digits, hyphens or underscores.",
    );
    assert_refused(
        &import(instance, &format!("contoso/{REPOSITORY}"), &sample()),
        404,
        "NotFound",
        "Create the project with the Core REST API before importing its local PR fixture.",
    );
}

/// Only the Azure DevOps listener creates projects, so the refusal says to start it rather than to
/// create the project.
#[test]
fn an_import_without_the_devops_listener_says_how_to_start_it() {
    let instance = Instance::start(BIN, &[]);
    assert_refused(
        &import(&instance, &format!("contoso/{REPOSITORY}"), &sample()),
        400,
        "InvalidInput",
        "Start Azure Double with --devops-port before importing a fixture.",
    );
}

/// Each case breaks one rule of an otherwise valid document.
#[test]
fn an_import_checks_each_field_of_the_document() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let project = project(&organization);
    let target = format!("contoso/{project}");
    for (field, value) in [
        ("/actor/id", json!("demo author")),
        ("/actor/displayName", json!("")),
        ("/repository/id", json!("review/demo")),
        ("/repository/name", json!("")),
        ("/pullRequest/pullRequestId", json!(0)),
        ("/pullRequest/title", json!("")),
        ("/pullRequest/status", json!("notSet")),
        ("/pullRequest/sourceRefName", json!("review-demo")),
        ("/pullRequest/targetRefName", json!("refs/tags/main")),
        ("/pullRequest/reviewers/0/id", json!("avery green")),
        (
            "/pullRequest/reviewers/0/id",
            json!("30000000-0000-4000-8000-000000000002"),
        ),
        ("/pullRequest/reviewers/0/displayName", json!("")),
        ("/pullRequest/reviewers/0/vote", json!(3)),
    ] {
        let mut scenario = sample();
        *scenario.pointer_mut(field).expect("a field of the sample") = value.clone();
        let answer = import(instance, &target, &scenario);
        assert_eq!(answer.status, 400, "{field} {value}: {}", answer.text());
        assert_eq!(
            answer.json()["error"],
            json!({
                "code": "InvalidInput",
                "message": "The fixture needs named identities and repository, a positive PR number, active/completed/abandoned status, refs/heads branches, and distinct reviewers with votes -10, -5, 0, 5 or 10.",
            }),
            "{field} {value}"
        );
    }
    let show = format!("/api/management/devops/scenarios/{target}/{REPOSITORY}/42");
    assert_refused(
        &instance.call("GET", &show, None, None),
        404,
        "NotFound",
        "No local PR fixture exists at these IDs.",
    );
    let pull_requests = organization.json(
        "GET",
        &format!("{project}/_apis/git/pullRequests?searchCriteria.status=all&api-version=7.1"),
        PAT,
        &Value::Null,
    );
    assert_eq!(pull_requests["value"], json!([]), "{pull_requests}");
    let imported = import(instance, &target, &sample());
    assert_eq!(imported.status, 200, "{}", imported.text());
}

/// One project keeps one ID for each repository name, and one name for each repository ID.
#[test]
fn an_import_refuses_a_held_repository_name_or_id_in_another_pair() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let target = format!("contoso/{}", project(&organization));
    let imported = import(instance, &target, &sample());
    assert_eq!(imported.status, 200, "{}", imported.text());
    for (field, value) in [
        ("id", "20000000-0000-4000-8000-000000000002"),
        ("name", "release-demo"),
    ] {
        let mut scenario = sample();
        scenario["pullRequest"]["pullRequestId"] = json!(43);
        scenario["repository"]["name"] = json!("Review-Demo");
        scenario["repository"][field] = json!(value);
        assert_refused(
            &import(instance, &target, &scenario),
            409,
            "RepositoryAlreadyExists",
            "Another repository of this project has this repository's name or ID. Give each repository one ID and a name no other repository has, compared without case.",
        );
    }
}

#[test]
fn refused_thread_and_reviewer_writes_leave_an_imported_pull_request_unchanged() {
    const THREAD: &str = "Thread creation supports one text comment with parentCommentId 0 in an active or closed thread.";
    const MENTION: &str = "A mention must have the form @<identity-id>.";
    const FLAG: &str = "The reviewer patch accepts only {isFlagged: boolean}; votes are reset with the collection PATCH.";
    let organization = Organization::start();
    let project = project(&organization);
    let imported = import(
        &organization.instance,
        &format!("contoso/{project}"),
        &sample(),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    let root = format!("{project}/_apis/git/repositories/{REPOSITORY}/pullRequests/42");
    let write = |method: &str, path: &str, body: &str| {
        organization.call(
            method,
            &format!("{root}/{path}?api-version=7.1"),
            PAT,
            body.as_bytes(),
        )
    };
    let read = |path: &str| {
        organization.json(
            "GET",
            &format!("{root}{path}?api-version=7.1"),
            PAT,
            &Value::Null,
        )
    };
    let before = read("");
    let reviewer = format!("reviewers/{REVIEWER}");

    for (method, path) in [("POST", "threads"), ("PATCH", reviewer.as_str())] {
        let answer = write(method, path, "{");
        assert_eq!(answer.status, 400, "{path}: {}", answer.text());
        assert_eq!(
            answer.json(),
            json!({"message": "The request body must be JSON.", "typeKey": "InvalidJson"})
        );
    }

    let comment = json!({"parentCommentId": 0, "commentType": "text", "content": "Please review."});
    let with = |field: &str, value: Value| {
        let mut comment = comment.clone();
        comment[field] = value;
        json!({"comments": [comment], "status": "active"})
    };
    let refused = |method: &str, path: &str, body: &Value, message: &str| {
        let answer = write(method, path, &body.to_string());
        assert_eq!(answer.status, 501, "{path} {body}: {}", answer.text());
        assert_eq!(
            answer.json(),
            json!({"message": message, "typeKey": "AzureDoubleUnsupported"}),
            "{path} {body}"
        );
    };
    for body in [
        json!({"comments": [comment]}),
        json!({"comments": [comment], "status": "fixed"}),
        json!({"comments": [comment], "status": "active", "properties": {}}),
        json!({"comments": [], "status": "active"}),
        json!({"comments": [comment, comment], "status": "active"}),
        with("parentCommentId", json!(1)),
        with("commentType", json!("system")),
        with("content", json!("")),
        with("isDeleted", json!(false)),
    ] {
        refused("POST", "threads", &body, THREAD);
    }
    let unclosed = with("content", json!(format!("@<{REVIEWER} Please review.")));
    refused("POST", "threads", &unclosed, MENTION);
    for body in [
        json!({}),
        json!({"vote": 0}),
        json!({"isFlagged": "true"}),
        json!({"isFlagged": true, "vote": 0}),
    ] {
        refused("PATCH", &reviewer, &body, FLAG);
    }
    assert_eq!(read(""), before);
    assert_eq!(read("/threads")["value"], json!([]));
}
