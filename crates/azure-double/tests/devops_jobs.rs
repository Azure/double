//! What an agent's listener does with a queued job: its session, the job message, lock renewal,
//! and the task package its worker downloads.

use std::io::Write as _;
use std::path::Path;

use crate::devops_agents::{Agent, EXPIRED, Organization, PAT};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

const TASK: &str = "d9bafed4-0b18-4f58-968d-86655b4d2ce9";
const POOL: &str = "_apis/distributedtask/pools/1";

/// A zip holding each path and its contents.
pub(crate) fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (path, contents) in files {
        archive
            .start_file(*path, zip::write::SimpleFileOptions::default())
            .expect("a zip entry");
        archive.write_all(contents).expect("the file is written");
    }
    archive.finish().expect("a zip").into_inner()
}

/// A zip holding `manifest` as its task.json.
fn task_zip(manifest: &Value) -> Vec<u8> {
    zip(&[("task.json", manifest.to_string().as_bytes())])
}

/// Installs a synthetic package with the `CmdLine` 2.283.0 task's id and version.
pub fn install_task(organization: &Organization) -> Vec<u8> {
    let bytes = task_zip(&json!({"id": TASK, "name": "CmdLine",
        "version": {"Major": 2, "Minor": 283, "Patch": 0}}));
    let package = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "devops-task-{}-{}.json",
        std::process::id(),
        organization.instance.port("portal")
    ));
    std::fs::write(
        &package,
        json!({"base64": STANDARD.encode(&bytes)}).to_string(),
    )
    .expect("the package is written");
    let installed = organization.instance.run_json(&[
        "devops",
        "task",
        "install",
        "--organization",
        "contoso",
        "--package",
        package.to_str().expect("a UTF-8 path"),
    ]);
    assert_eq!(installed["version"], "2.283.0", "{installed}");
    std::fs::remove_file(package).expect("the package is removed");
    bytes
}

pub fn queue(organization: &Organization) -> Value {
    organization.instance.run_json(&[
        "devops",
        "job",
        "queue",
        "--organization",
        "contoso",
        "--script",
        "echo hello",
    ])
}

pub fn open_session(organization: &Organization, agent: &Agent, token: &str) -> String {
    let session = organization.json(
        "POST",
        &format!("{POOL}/sessions"),
        token,
        &json!({"ownerName": "agent", "agent": {"id": agent.id}}),
    );
    session["sessionId"]
        .as_str()
        .expect("a session id")
        .to_owned()
}

/// The job request message the session's agent gets.
pub fn receive(organization: &Organization, session: &str, token: &str) -> Value {
    let message = organization.json(
        "GET",
        &format!("{POOL}/messages?sessionId={session}"),
        token,
        &Value::Null,
    );
    assert_eq!(
        message["messageType"], "PipelineAgentJobRequest",
        "{message}"
    );
    serde_json::from_str(message["body"].as_str().expect("a body")).expect("JSON")
}

#[test]
fn a_job_needs_the_task_it_runs() {
    let organization = Organization::start();
    let refused = organization.instance.run(&[
        "devops",
        "job",
        "queue",
        "--organization",
        "contoso",
        "--script",
        "echo hello",
    ]);
    assert!(!refused.status.success(), "{refused:?}");
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("devops task install"), "{error}");
}

#[test]
fn a_job_is_read_by_the_request_id_it_was_queued_with() {
    let organization = Organization::start();
    install_task(&organization);
    let queued = queue(&organization);
    let show = |request: &str| {
        organization.instance.run(&[
            "devops",
            "job",
            "show",
            "--organization",
            "contoso",
            "--request-id",
            request,
            "--output",
            "json",
        ])
    };
    for (request, message) in [
        ("999", "No job request 999 was queued in contoso."),
        (
            "first",
            "The request id is a number that 'devops job queue' returned.",
        ),
    ] {
        let refused = show(request);
        assert!(!refused.status.success(), "{refused:?}");
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(error.contains(message), "{error}");
    }
    let shown = show(&queued["requestId"].to_string());
    let shown: Value = serde_json::from_slice(&shown.stdout).expect("JSON");
    assert_eq!(shown["jobId"], queued["jobId"], "{shown}");
}

#[test]
fn a_listener_takes_a_queued_job_and_downloads_its_task() {
    let organization = Organization::start();
    let agent = organization.register("agent-one");
    let token = organization.listener(&agent);
    let package = install_task(&organization);
    let queued = queue(&organization);
    assert_eq!(queued["state"], "queued", "{queued}");

    let session = open_session(&organization, &agent, &token);
    let job = receive(&organization, &session, &token);
    assert_eq!(job["jobId"], queued["jobId"], "{job}");
    assert_eq!(job["steps"][0]["inputs"]["script"], "echo hello", "{job}");
    let request = queued["requestId"].as_u64().expect("a request id");
    let acknowledged = organization.call(
        "DELETE",
        &format!("{POOL}/messages/{request}?sessionId={session}"),
        &token,
        b"",
    );
    assert_eq!(acknowledged.status, 200, "{}", acknowledged.text());
    let unknown = organization.call(
        "DELETE",
        &format!("{POOL}/messages/999?sessionId={session}"),
        &token,
        b"",
    );
    assert_eq!(unknown.status, 404, "{}", unknown.text());
    let empty = organization.call(
        "GET",
        &format!("{POOL}/messages?sessionId={session}"),
        &token,
        b"",
    );
    assert_eq!(empty.status, 204, "{}", empty.text());

    let renewed = organization.json(
        "PATCH",
        &format!("{POOL}/jobrequests/{request}"),
        &token,
        &json!({}),
    );
    assert_eq!(renewed["reservedAgent"]["id"], agent.id, "{renewed}");

    let zip = organization.call(
        "GET",
        &format!("_apis/distributedtask/tasks/{TASK}/2.283.0"),
        PAT,
        b"",
    );
    assert_eq!(zip.status, 404, "without Accept: application/zip");
    let downloaded = organization.send(
        "GET",
        &format!("_apis/distributedtask/tasks/{TASK}/2.283.0"),
        PAT,
        "application/zip",
        b"",
    );
    assert_eq!(downloaded.status, 200, "{}", downloaded.text());
    assert_eq!(downloaded.body, package);
    for (query, status) in [("?versionString=2.283.0", 200), ("", 404)] {
        let queried = organization.send(
            "GET",
            &format!("_apis/distributedtask/tasks/{TASK}{query}"),
            PAT,
            "application/zip",
            b"",
        );
        assert_eq!(queried.status, status, "{query}");
        assert!(
            status == 200 || queried.text().contains("versionString"),
            "{}",
            queried.text()
        );
    }
    let job_token = job["resources"]["endpoints"][0]["authorization"]["parameters"]["AccessToken"]
        .as_str()
        .expect("a job token");
    let by_worker = organization.send(
        "GET",
        &format!("_apis/distributedtask/tasks/{TASK}/2.283.0"),
        &format!("Bearer {job_token}"),
        "application/zip",
        b"",
    );
    assert_eq!(by_worker.body, package, "{}", by_worker.status);
    let closed = organization.call("DELETE", &format!("{POOL}/sessions/{session}"), &token, b"");
    assert_eq!(closed.status, 200, "{}", closed.text());
}

#[test]
fn an_agent_cannot_act_on_another_agents_session_or_request() {
    let organization = Organization::start();
    let (one, two) = (
        organization.register("agent-one"),
        organization.register("agent-two"),
    );
    let (first, second) = (organization.listener(&one), organization.listener(&two));
    install_task(&organization);
    let request = queue(&organization)["requestId"]
        .as_u64()
        .expect("a request id");
    let session = open_session(&organization, &one, &first);
    receive(&organization, &session, &first);

    let messages = format!("{POOL}/messages?sessionId={session}");
    let read = organization.call("GET", &messages, &second, b"");
    assert_eq!(read.status, 404, "{}", read.text());
    let closed = organization.call(
        "DELETE",
        &format!("{POOL}/sessions/{session}"),
        &second,
        b"",
    );
    assert_eq!(closed.status, 404, "{}", closed.text());
    let renewed = organization.call(
        "PATCH",
        &format!("{POOL}/jobrequests/{request}"),
        &second,
        b"{}",
    );
    assert_eq!(renewed.status, 403, "{}", renewed.text());
    let other = open_session(&organization, &two, &second);
    for session in [&session, &other] {
        let deleted = organization.call(
            "DELETE",
            &format!("{POOL}/messages/{request}?sessionId={session}"),
            &second,
            b"",
        );
        assert_eq!(deleted.status, 404, "{}", deleted.text());
    }
    let still_open =
        organization.call("DELETE", &format!("{POOL}/sessions/{session}"), &first, b"");
    assert_eq!(still_open.status, 200, "{}", still_open.text());
}

#[test]
fn a_listener_request_that_cannot_be_read_changes_nothing() {
    let organization = Organization::start();
    let agent = organization.register("agent-one");
    let token = organization.listener(&agent);
    install_task(&organization);
    let request = queue(&organization)["requestId"]
        .as_u64()
        .expect("a request id");
    let sessions = format!("{POOL}/sessions");
    let job_request = format!("{POOL}/jobrequests/{request}");
    let status = || {
        let agents = organization.json("GET", &format!("{POOL}/agents"), PAT, &Value::Null);
        agents["value"][0]["status"].clone()
    };
    let refuse_bodies = |method: &str, path: &str, names: &str| {
        for body in ["", "{", "null", "[]", "\"text\"", "1"] {
            let refused = organization.call(method, path, &token, body.as_bytes());
            assert_eq!(refused.status, 400, "{path} {body}: {}", refused.text());
            assert!(refused.text().contains(names), "{}", refused.text());
        }
    };

    refuse_bodies("POST", &sessions, "TaskAgentSession");
    assert_eq!(status(), "offline", "no session opened");
    let session = open_session(&organization, &agent, &token);
    assert_eq!(status(), "online");
    receive(&organization, &session, &token);

    refuse_bodies("PATCH", &job_request, "TaskAgentJobRequest");
    for unknown in ["999", "first"] {
        let path = format!("{POOL}/jobrequests/{unknown}");
        let refused = organization.call("PATCH", &path, &token, b"{}");
        assert_eq!(refused.status, 404, "{unknown}: {}", refused.text());
    }
    let renewed = organization.json("PATCH", &job_request, &token, &json!({}));
    assert_eq!(renewed["requestId"], request, "{renewed}");
}

#[test]
fn a_session_needs_a_listener_token_that_has_not_expired() {
    let organization = Organization::start();
    let agent = organization.register("agent-one");
    let token = organization.listener(&agent);
    let sessions = format!("{POOL}/sessions");

    let with_pat = organization.call("POST", &sessions, PAT, b"{}");
    assert_eq!(with_pat.status, 403, "{}", with_pat.text());
    organization
        .instance
        .run_json(&["time", "set", "--instant", EXPIRED]);
    let expired = organization.call("POST", &sessions, &token, b"{}");
    assert_eq!(expired.status, 401, "{}", expired.text());
}

#[test]
fn a_task_install_refuses_a_bad_package_and_an_installed_version() {
    let organization = Organization::start();
    let package = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "devops-refused-task-{}-{}.json",
        std::process::id(),
        organization.instance.port("portal")
    ));
    let install_document = |document: Value| {
        std::fs::write(&package, document.to_string()).expect("the package is written");
        let output = organization.instance.run(&[
            "devops",
            "task",
            "install",
            "--organization",
            "contoso",
            "--package",
            package.to_str().expect("a UTF-8 path"),
        ]);
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let install = |base64: String| install_document(json!({ "base64": base64 }));
    for document in [json!({}), json!({"base64": 1})] {
        let refused = install_document(document);
        assert!(refused.contains("must contain base64"), "{refused}");
    }
    let version = json!({"Major": 2, "Minor": 283, "Patch": 0});
    for manifest in [
        json!({"name": "CmdLine", "version": version}),
        json!({"id": TASK, "name": "CmdLine"}),
        json!({"id": TASK, "version": version}),
        json!({"id": TASK, "name": "CmdLine",
            "version": {"Major": "2", "Minor": 283, "Patch": 0}}),
    ] {
        let refused = install(STANDARD.encode(task_zip(&manifest)));
        assert!(refused.contains("task.json"), "{manifest}: {refused}");
    }
    let refused = install("not base64".to_owned());
    assert!(refused.contains("Invalid task base64"), "{refused}");
    let refused = install("A".repeat(12 * 1024 * 1024));
    assert!(refused.contains("8 MiB"), "{refused}");
    // Valid metadata that compresses to a small package and expands to one byte over the limit.
    let mut oversized = json!({"id": TASK, "name": "CmdLine", "version": version,
        "padding": ""});
    oversized["padding"] = json!("a".repeat(1024 * 1024 + 1 - oversized.to_string().len()));
    let refused = install(STANDARD.encode(task_zip(&oversized)));
    assert!(refused.contains("1 MiB"), "{refused}");
    // One byte less is within it. The other version keeps it apart from the task installed below.
    oversized["version"]["Patch"] = json!(1);
    oversized["padding"] = json!("");
    oversized["padding"] = json!("a".repeat(1024 * 1024 - oversized.to_string().len()));
    let accepted = install(STANDARD.encode(task_zip(&oversized)));
    assert!(accepted.is_empty(), "{accepted}");
    std::fs::remove_file(&package).expect("the package is removed");

    install_task(&organization);
    let manifest = json!({"id": TASK, "name": "CmdLine", "version": version});
    let refused = install(STANDARD.encode(task_zip(&manifest)));
    assert!(refused.contains("TaskAlreadyInstalled"), "{refused}");
    std::fs::remove_file(package).expect("the package is removed");
}
