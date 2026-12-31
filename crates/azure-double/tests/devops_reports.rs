//! What the agent's worker reports with the job's own token: timeline records, the live console
//! feed, logs, and the completion event.

use crate::devops_agents::{EXPIRED, Organization, PAT};
use crate::devops_jobs::{install_task, open_session, queue, receive};
use serde_json::{Value, json};

/// A job an agent has received: its request id, its plan's path, its token, and the agent's own
/// token.
struct Running {
    organization: Organization,
    request: String,
    plan: String,
    timeline: String,
    token: String,
    listener: String,
}

impl Running {
    fn start() -> Self {
        let organization = Organization::start();
        let agent = organization.register("agent-one");
        let listener = organization.listener(&agent);
        install_task(&organization);
        let queued = queue(&organization);
        let session = open_session(&organization, &agent, &listener);
        let job = receive(&organization, &session, &listener);
        let text = |value: &Value| value.as_str().expect("text").to_owned();
        Self {
            request: queued["requestId"].to_string(),
            plan: format!(
                "{}/_apis/distributedtask/hubs/build/plans/{}",
                text(&job["plan"]["scopeIdentifier"]),
                text(&job["plan"]["planId"])
            ),
            timeline: text(&job["timeline"]["id"]),
            token: format!(
                "Bearer {}",
                text(
                    &job["resources"]["endpoints"][0]["authorization"]["parameters"]["AccessToken"]
                )
            ),
            listener,
            organization,
        }
    }

    fn post(&self, path: &str, body: &[u8]) -> u16 {
        let method = if path.ends_with("records") {
            "PATCH"
        } else {
            "POST"
        };
        let path = format!("{}/{path}?api-version=7.1", self.plan);
        self.organization
            .call(method, &path, &self.token, body)
            .status
    }

    fn show(&self) -> Value {
        self.organization.instance.run_json(&[
            "devops",
            "job",
            "show",
            "--organization",
            "contoso",
            "--request-id",
            &self.request,
        ])
    }
}

// covers: azure-devops Events_Post Event
// covers: azure-devops Logs_Append Log Content
// covers: azure-devops Logs_Create
// covers: azure-devops Records_Update
#[test]
fn a_finished_job_keeps_what_its_worker_reported() {
    let job = Running::start();
    let records = format!("timelines/{}/records", job.timeline);
    let update = json!({"count": 1, "value": [
        {"id": "step", "type": "Task", "name": "CmdLine", "state": "inProgress"}]});
    assert_eq!(job.post(&records, update.to_string().as_bytes()), 200);
    let update = json!({"count": 1, "value": [
        {"id": "step", "state": "completed", "result": "succeeded", "name": null}]});
    assert_eq!(job.post(&records, update.to_string().as_bytes()), 200);
    let feed = format!("{records}/step/feed");
    let lines = json!({"count": 1, "value": ["hello"]});
    assert_eq!(job.post(&feed, lines.to_string().as_bytes()), 200);

    let log = job.organization.json(
        "POST",
        &format!("{}/logs?api-version=7.1", job.plan),
        &job.token,
        &json!({"path": "logs/step"}),
    );
    let log = format!("logs/{}", log["id"]);
    assert_eq!(job.post(&log, b"first\n"), 200);
    assert_eq!(job.post(&log, b"second\n"), 200);
    assert_eq!(job.post("logs/999", b"lost\n"), 404);
    let completed = json!({"name": "JobCompleted", "result": "succeeded"});
    assert_eq!(job.post("events", completed.to_string().as_bytes()), 200);

    let shown = job.show();
    assert_eq!(shown["state"], "completed", "{shown}");
    assert_eq!(shown["result"], "succeeded", "{shown}");
    assert_eq!(shown["feed"], json!(["hello"]), "{shown}");
    assert_eq!(shown["log"], "first\nsecond\n", "{shown}");
    assert_eq!(shown["records"][0]["name"], "CmdLine", "{shown}");
    assert_eq!(shown["records"][0]["result"], "succeeded", "{shown}");

    let changed = json!({"name": "JobCompleted", "result": "failed"});
    assert_eq!(job.post("events", changed.to_string().as_bytes()), 409);
    assert_eq!(job.post(&log, b"late\n"), 409);
    assert_eq!(job.show(), shown);
}

#[test]
fn a_job_token_reaches_only_its_own_plan_until_it_expires() {
    let job = Running::start();
    let logs = format!("{}/logs", job.plan);
    let other = logs.replace("/plans/", "/plans/0");
    let log = br#"{"path": "logs/step"}"#;
    let answer = job.organization.call("POST", &other, &job.token, log);
    assert_eq!(answer.status, 404, "{}", answer.text());
    let sessions = job.organization.call(
        "POST",
        "_apis/distributedtask/pools/1/sessions",
        &job.token,
        b"{}",
    );
    assert_eq!(sessions.status, 403, "{}", sessions.text());

    job.organization
        .instance
        .run_json(&["time", "set", "--instant", EXPIRED]);
    let expired = job.organization.call("POST", &logs, &job.token, b"{}");
    assert_eq!(expired.status, 401, "{}", expired.text());
}

/// Each caller is valid for other routes, so the answer is `403` and not `401`.
#[test]
fn a_restricted_route_refuses_the_other_valid_callers() {
    let job = Running::start();
    let (listener, worker) = (job.listener.as_str(), job.token.as_str());
    let pool = "_apis/distributedtask/pools/1";
    let records = format!("{}/timelines/{}/records", job.plan, job.timeline);
    let cases = [
        ("POST", format!("{pool}/agents"), [listener, worker]),
        ("POST", format!("{pool}/sessions"), [PAT, worker]),
        ("DELETE", format!("{pool}/sessions/1"), [PAT, worker]),
        ("GET", format!("{pool}/messages"), [PAT, worker]),
        ("DELETE", format!("{pool}/messages/1"), [PAT, worker]),
        ("PATCH", format!("{pool}/jobrequests/1"), [PAT, worker]),
        ("PATCH", records.clone(), [PAT, listener]),
        ("POST", format!("{records}/step/feed"), [PAT, listener]),
        ("POST", format!("{}/logs", job.plan), [PAT, listener]),
        ("POST", format!("{}/logs/1", job.plan), [PAT, listener]),
        ("POST", format!("{}/events", job.plan), [PAT, listener]),
    ];
    for (method, path, refused) in &cases {
        for caller in refused {
            let answer = job.organization.call(method, path, caller, b"{}");
            assert_eq!(answer.status, 403, "{method} {path}: {}", answer.text());
        }
    }
}

#[test]
fn a_report_the_service_cannot_store_is_refused() {
    let job = Running::start();
    let records = format!("timelines/{}/records", job.timeline);
    let before = job.show();
    assert_eq!(job.post(&records, b"not JSON"), 400);
    assert_eq!(job.post(&records, b"{}"), 400);
    assert_eq!(
        job.post(&records, br#"{"value": [{"name": "CmdLine"}]}"#),
        400
    );
    for body in ["{}", r#"{"value": ["hello", 1]}"#] {
        let feed = format!("{records}/step/feed");
        assert_eq!(job.post(&feed, body.as_bytes()), 400, "{body}");
    }
    for body in ["{}", r#"{"path": 1}"#, "null", "[]", "\"text\"", "1"] {
        assert_eq!(job.post("logs", body.as_bytes()), 400, "{body}");
    }
    let elsewhere = "timelines/elsewhere/records";
    assert_eq!(job.post(elsewhere, br#"{"value": [{"id": "step"}]}"#), 404);
    let feed = format!("{elsewhere}/step/feed");
    assert_eq!(job.post(&feed, br#"{"value": ["hello"]}"#), 404);
    assert_eq!(job.post("events", br#"{"name": "TaskStarted"}"#), 501);
    assert_eq!(job.post("events", br#"{"name": "JobCompleted"}"#), 400);
    assert_eq!(job.show(), before);
}
