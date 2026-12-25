//! What the listener does with a job: sessions, job messages, lock renewal, and the task the
//! worker downloads, with the management commands that install a task and queue and read a job.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;

use azure_double_provider::http::header::{ACCEPT, CONTENT_TYPE};
use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::secret::opaque;
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply, Response,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use super::{Agents, Grant, Holder, Job, LOCK_SECONDS, POOL_ID, bad_request, forbidden};
use crate::protocol::{decoded_query, error, json_response, organization_url, query, service_time};

/// The id the CmdLine@2 task publishes in its task.json.
const CMDLINE_TASK: &str = "d9bafed4-0b18-4f58-968d-86655b4d2ce9";
const CMDLINE_VERSION: &str = "2.283.0";
const TASK_LIMIT: usize = 8 * 1024 * 1024;
/// The most of an expanded task.json that an install reads and parses.
const MANIFEST_LIMIT: usize = 1024 * 1024;

const ORGANIZATION: Field = Field {
    name: "organization",
    kind: Kind::Text,
    required: true,
    summary: "The local Azure DevOps organization.",
};

impl Agents {
    pub(super) fn create_session(
        &self,
        call: &Call<'_>,
        organization: &str,
        agent: u64,
    ) -> Response {
        let Ok(mut session) = serde_json::from_slice::<Map<String, Value>>(call.request.body())
        else {
            return bad_request("The request body must be a TaskAgentSession in JSON.");
        };
        let id = self.update(|db| {
            let id = db.guid();
            let org = db.organization(organization);
            org.sessions.insert(id.clone(), agent);
            if let Some(record) = org.agents.get_mut(&agent) {
                record.record["status"] = json!("online");
            }
            id
        });
        session.insert("sessionId".into(), json!(id));
        json_response(StatusCode::OK, &Value::Object(session))
    }

    pub(super) fn delete_session(
        &self,
        call: &Call<'_>,
        organization: &str,
        agent: u64,
    ) -> Response {
        let session = call.param("sessionId").unwrap_or_default().to_owned();
        let closed = self.update(|db| {
            let org = db.organization(organization);
            if org.sessions.get(&session) != Some(&agent) {
                return false;
            }
            org.sessions.remove(&session);
            if let Some(record) = org.agents.get_mut(&agent) {
                record.record["status"] = json!("offline");
            }
            true
        });
        if closed {
            Response::new(Bytes::new())
        } else {
            session_missing()
        }
    }

    pub(super) fn message(&self, call: &Call<'_>, organization: &str, agent: u64) -> Response {
        let session = query(call, "sessionId").unwrap_or_default().to_owned();
        let url = organization_url(call);
        let Ok((now, seconds)) = service_time(&self.clock) else {
            return no_content();
        };
        let Ok(fresh) = opaque() else {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RandomSourceUnavailable",
                "The operating system's random source returned no bytes for an access token.",
            );
        };
        let message =
            self.update(|db| {
                let org = db.organization(organization);
                if org.sessions.get(&session) != Some(&agent) {
                    return Err(());
                }
                let org_id = org.id.clone();
                let Some((&request, job)) = org.jobs.iter_mut().find(|(_, job)| {
                    !job.acknowledged && job.agent.is_none_or(|owner| owner == agent)
                }) else {
                    return Ok(None);
                };
                job.delivered = true;
                job.agent = Some(agent);
                let token = job.token.get_or_insert_with(|| fresh.clone()).clone();
                let body = job_message(&JobContext {
                    job,
                    request,
                    url: &url,
                    token: &token,
                    collection: &org_id,
                    now: &now,
                });
                org.tokens
                    .entry(token)
                    .or_insert_with(|| Grant::new(Holder::Job(request), seconds));
                Ok(Some((request, body)))
            });
        match message {
            Err(()) => session_missing(),
            Ok(None) => no_content(),
            Ok(Some((request, body))) => json_response(
                StatusCode::OK,
                &json!({
                    "messageId": request,
                    "messageType": "PipelineAgentJobRequest",
                    "body": body.to_string(),
                }),
            ),
        }
    }

    pub(super) fn acknowledge(&self, call: &Call<'_>, organization: &str, agent: u64) -> Response {
        let session = query(call, "sessionId").unwrap_or_default().to_owned();
        let message = call
            .param("messageId")
            .and_then(|id| id.parse::<u64>().ok());
        let acknowledged = self.update(|db| {
            let org = db.organization(organization);
            if org.sessions.get(&session) != Some(&agent) {
                return Err(session_missing());
            }
            match message.and_then(|id| org.jobs.get_mut(&id)) {
                Some(job) if job.agent == Some(agent) => {
                    job.acknowledged = true;
                    Ok(())
                }
                _ => Err(request_missing()),
            }
        });
        match acknowledged {
            Ok(()) => Response::new(Bytes::new()),
            Err(refusal) => refusal,
        }
    }

    pub(super) fn update_request(
        &self,
        call: &Call<'_>,
        organization: &str,
        agent: u64,
    ) -> Response {
        let Ok(request) = call.param("requestId").unwrap_or_default().parse::<u64>() else {
            return request_missing();
        };
        let Ok(mut input) = serde_json::from_slice::<Map<String, Value>>(call.request.body())
        else {
            return bad_request("The request body must be a TaskAgentJobRequest in JSON.");
        };
        let Ok((_, now)) = service_time(&self.clock) else {
            return request_missing();
        };
        let holder = self
            .read(organization, |org| {
                org.jobs.get(&request).map(|job| job.agent)
            })
            .flatten();
        match holder {
            None => return request_missing(),
            Some(holder) if holder != Some(agent) => return forbidden(),
            Some(_) => {}
        }
        let locked = time::OffsetDateTime::from_unix_timestamp(now + LOCK_SECONDS)
            .ok()
            .and_then(|at| {
                at.format(&time::format_description::well_known::Rfc3339)
                    .ok()
            });
        input.insert("requestId".into(), json!(request));
        input.insert("poolId".into(), json!(POOL_ID));
        input.insert("lockedUntil".into(), json!(locked));
        input.insert("reservedAgent".into(), json!({ "id": agent }));
        json_response(StatusCode::OK, &Value::Object(input))
    }

    pub(super) fn task(&self, call: &Call<'_>, organization: &str) -> Response {
        let id = call
            .param("taskId")
            .unwrap_or_default()
            .to_ascii_lowercase();
        // The version comes from the path or from the `versionString` query.
        let version = match decoded_query(call, "versionString") {
            Ok(queried) => call.param("versionString").map(str::to_owned).or(queried),
            Err(refusal) => return refusal,
        };
        let Some(version) = version else {
            return error(
                StatusCode::NOT_FOUND,
                "TaskDefinitionNotFoundException",
                "Name the task's version in the path or in the 'versionString' query.",
            );
        };
        let wants_zip = call
            .request
            .headers()
            .get(ACCEPT)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|accept| accept.contains("application/zip"));
        let zip = self
            .read(organization, |org| {
                org.tasks.get(&task_key(&id, &version)).cloned()
            })
            .flatten();
        match (wants_zip, zip) {
            (true, Some(zip)) => {
                let mut response = Response::new(Bytes::from(zip.as_ref().clone()));
                response
                    .headers_mut()
                    .insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
                response
            }
            _ => error(
                StatusCode::NOT_FOUND,
                "TaskDefinitionNotFoundException",
                "Install the task's zip with 'azure-double devops task install' first.",
            ),
        }
    }

    pub(super) fn queue(
        &self,
        call: &Manage<'_>,
        organization: &str,
    ) -> Result<Reply, ManagementError> {
        let script = call.text("script").unwrap_or_default().to_owned();
        let task = task_key(CMDLINE_TASK, CMDLINE_VERSION);
        if self.read(organization, |org| org.tasks.contains_key(&task)) != Some(true) {
            return Err(ManagementError::invalid_input(format!(
                "Install the CmdLine {CMDLINE_VERSION} task in {organization} with 'devops task install' before queuing a job."
            )));
        }
        let (request, job) = self.update(|db| {
            let request = db.id();
            let job = Job {
                project: db.guid(),
                plan: db.guid(),
                timeline: db.guid(),
                id: db.guid(),
                step: db.guid(),
                script: script.clone(),
                agent: None,
                delivered: false,
                acknowledged: false,
                token: None,
                result: None,
                feed: Vec::new(),
                records: BTreeMap::new(),
                logs: BTreeMap::new(),
            };
            db.organization(organization)
                .jobs
                .insert(request, job.clone());
            (request, job)
        });
        Ok(Reply::Item(Record {
            fields: job.summary(request),
            version: None,
        }))
    }

    pub(super) fn show(
        &self,
        call: &Manage<'_>,
        organization: &str,
    ) -> Result<Reply, ManagementError> {
        let request = call
            .text("requestId")
            .and_then(|id| id.parse::<u64>().ok())
            .ok_or_else(|| {
                ManagementError::invalid_input(
                    "The request id is a number that 'devops job queue' returned.",
                )
            })?;
        self.read(organization, |org| {
            org.jobs.get(&request).map(|job| job.summary(request))
        })
        .flatten()
        .map(|fields| {
            Reply::Item(Record {
                fields,
                version: None,
            })
        })
        .ok_or_else(|| {
            ManagementError::not_found(format!(
                "No job request {request} was queued in {organization}."
            ))
        })
    }

    pub(super) fn install(
        &self,
        call: &Manage<'_>,
        organization: &str,
    ) -> Result<Reply, ManagementError> {
        let encoded = call
            .document("package")
            .and_then(|package| package.get("base64"))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ManagementError::invalid_input(
                    "The package document must contain base64, holding the task's zip.",
                )
            })?;
        if encoded.len() > TASK_LIMIT.div_ceil(3) * 4 {
            return Err(ManagementError::invalid_input(
                "The local task limit is 8 MiB compressed.",
            ));
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|why| ManagementError::invalid_input(format!("Invalid task base64: {why}")))?;
        let manifest = task_manifest(&bytes);
        if manifest
            .as_ref()
            .is_some_and(|manifest| manifest.len() > MANIFEST_LIMIT)
        {
            return Err(ManagementError::invalid_input(
                "The local task.json limit is 1 MiB expanded.",
            ));
        }
        let (id, name, version) = manifest
            .and_then(|manifest| serde_json::from_slice::<Value>(&manifest).ok())
            .as_ref()
            .and_then(task_identity)
            .ok_or_else(|| {
                ManagementError::invalid_input(
                    "The zip must hold a task.json with a string id and name, and a version whose Major, Minor and Patch are numbers.",
                )
            })?;
        let key = task_key(&id, &version);
        let bytes = Arc::new(bytes);
        let added = self.update(|db| {
            let tasks = &mut db.organization(organization).tasks;
            let added = !tasks.contains_key(&key);
            if added {
                tasks.insert(key.clone(), Arc::clone(&bytes));
            }
            added
        });
        if !added {
            return Err(ManagementError::new(
                StatusCode::CONFLICT,
                "TaskAlreadyInstalled",
                format!(
                    "Task {id} {version} is already installed in {organization}. Queue a job with it, or install another version."
                ),
            ));
        }
        let mut fields = Map::new();
        fields.insert("id".into(), json!(id));
        fields.insert("name".into(), json!(name));
        fields.insert("version".into(), json!(version));
        Ok(Reply::Item(Record {
            fields,
            version: None,
        }))
    }
}

struct JobContext<'a> {
    job: &'a Job,
    request: u64,
    url: &'a str,
    token: &'a str,
    collection: &'a str,
    now: &'a str,
}

/// The `PipelineAgentJobRequest` body for a job whose single step is CmdLine@2.
fn job_message(context: &JobContext<'_>) -> Value {
    let JobContext {
        job,
        request,
        url,
        token,
        collection,
        now,
    } = *context;
    let variable = |value: &str| json!({ "value": value });
    let mut variables = Map::new();
    for (name, value) in [
        ("system.collectionId", collection),
        ("system.collectionUri", url),
        ("system.teamFoundationCollectionUri", url),
        ("system.taskDefinitionsUri", url),
        ("system.teamProjectId", job.project.as_str()),
        ("system.teamProject", "project"),
        ("system.definitionId", "1"),
        ("system.planId", job.plan.as_str()),
        ("system.timelineId", job.timeline.as_str()),
        ("system.jobId", job.id.as_str()),
        ("system.hostType", "build"),
        ("system.servertype", "Hosted"),
        ("system.culture", "en-US"),
        ("system.debug", "false"),
        ("build.buildId", "1"),
        ("build.syncSources", "false"),
        ("build.buildNumber", "1"),
        ("build.definitionName", "azure-double"),
        ("build.repository.clean", "false"),
    ] {
        variables.insert(name.to_owned(), variable(value));
    }
    json!({
        "messageType": "PipelineAgentJobRequest",
        "plan": {
            "scopeIdentifier": job.project,
            "planType": "Build",
            "version": 10,
            "planId": job.plan,
            "planGroup": format!("Build:{}:1", job.project),
            "artifactUri": "vstfs:///Build/Build/1",
            "artifactLocation": null,
            "definition": { "id": 1, "name": "azure-double" },
            "owner": { "id": 1, "name": "1" },
        },
        "timeline": { "id": job.timeline, "changeId": 1, "location": null },
        "jobId": job.id,
        "jobDisplayName": "Job",
        "jobName": "__default",
        "requestId": request,
        "lockedUntil": now,
        "resources": {
            "endpoints": [{
                "id": "00000002-0000-8888-8000-000000000000",
                "name": "SystemVssConnection",
                "type": "ExternalTfs",
                "url": url,
                "authorization": { "scheme": "OAuth", "parameters": { "AccessToken": token } },
                "isShared": false,
                "isReady": true,
                "data": {},
            }],
            "repositories": [],
            "containers": [],
        },
        "workspace": {},
        "variables": variables,
        "mask": [{ "type": "regex", "value": token }],
        "steps": [{
            "type": "task",
            "reference": { "id": CMDLINE_TASK, "name": "CmdLine", "version": CMDLINE_VERSION },
            "id": job.step,
            "name": "CmdLine",
            "displayName": "CmdLine",
            "enabled": true,
            "condition": "succeeded()",
            "continueOnError": false,
            "timeoutInMinutes": 0,
            "inputs": { "script": job.script, "workingDirectory": "$(Agent.TempDirectory)", "failOnStderr": "false" },
            "environment": {},
        }],
        "contextData": {},
        "fileTable": [],
    })
}

/// The expanded task.json of a task's zip, read to one byte past [`MANIFEST_LIMIT`] at most,
/// whatever size the zip declares for it.
fn task_manifest(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let file = archive.by_name("task.json").ok()?;
    let mut manifest = Vec::new();
    file.take(MANIFEST_LIMIT as u64 + 1)
        .read_to_end(&mut manifest)
        .ok()?;
    Some(manifest)
}

/// The id, name and version a task.json states.
fn task_identity(manifest: &Value) -> Option<(String, String, String)> {
    let number = |part: &str| manifest["version"][part].as_u64();
    let version = format!(
        "{}.{}.{}",
        number("Major")?,
        number("Minor")?,
        number("Patch")?
    );
    Some((
        manifest["id"].as_str()?.to_ascii_lowercase(),
        manifest["name"].as_str()?.to_owned(),
        version,
    ))
}

fn task_key(id: &str, version: &str) -> String {
    format!("{id}@{version}")
}

fn no_content() -> Response {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::NO_CONTENT;
    response
}

fn session_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "TaskAgentSessionExpiredException",
        "The session is not open for this agent.",
    )
}

fn request_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "TaskAgentJobNotFoundException",
        "No job request has that id.",
    )
}

const JOB: &[Field] = &[
    Field {
        name: "requestId",
        kind: Kind::Integer,
        required: true,
        summary: "The job request id the agent receives.",
    },
    Field {
        name: "jobId",
        kind: Kind::Text,
        required: true,
        summary: "The job id.",
    },
    Field {
        name: "planId",
        kind: Kind::Text,
        required: true,
        summary: "The id of the job's plan.",
    },
    Field {
        name: "timelineId",
        kind: Kind::Text,
        required: true,
        summary: "The id of the job's timeline.",
    },
    Field {
        name: "script",
        kind: Kind::Text,
        required: true,
        summary: "The script text the step runs.",
    },
    Field {
        name: "state",
        kind: Kind::Text,
        required: true,
        summary: "queued, inProgress or completed.",
    },
    Field {
        name: "result",
        kind: Kind::Text,
        required: false,
        summary: "The result the agent reported when the job completed: succeeded or failed.",
    },
    Field {
        name: "records",
        kind: Kind::List,
        required: true,
        summary: "The timeline records the agent reported.",
    },
    Field {
        name: "feed",
        kind: Kind::List,
        required: true,
        summary: "The live console lines the agent posted while the step ran.",
    },
    Field {
        name: "log",
        kind: Kind::Text,
        required: true,
        summary: "The log lines the agent uploaded.",
    },
];

pub(super) fn operations() -> Vec<Operation> {
    vec![
        Operation {
            id: "devops.job.queue",
            noun: "devops job",
            verb: "queue",
            summary: "Queue a job in the Default pool whose single step is a CmdLine@2 script.",
            method: Method::POST,
            path: "/devops/jobs/{organization}",
            input: &[
                ORGANIZATION,
                Field {
                    name: "script",
                    kind: Kind::Text,
                    required: true,
                    summary: "The script text the step runs.",
                },
            ],
            output: Output::Item(JOB),
        },
        Operation {
            id: "devops.job.show",
            noun: "devops job",
            verb: "show",
            summary: "Read a queued job's state, result, timeline records and log.",
            method: Method::GET,
            path: "/devops/jobs/{organization}/{requestId}",
            input: &[
                ORGANIZATION,
                Field {
                    name: "requestId",
                    kind: Kind::Text,
                    required: true,
                    summary: "The job request id 'devops job queue' returned.",
                },
            ],
            output: Output::Item(JOB),
        },
        Operation {
            id: "devops.task.install",
            noun: "devops task",
            verb: "install",
            summary: "Install a pipeline task's zip, which agents download, without contacting a feed.",
            method: Method::POST,
            path: "/devops/tasks/{organization}",
            input: &[
                ORGANIZATION,
                Field {
                    name: "package",
                    kind: Kind::Document,
                    required: true,
                    summary: "A JSON object with base64 holding the task's zip.",
                },
            ],
            output: Output::Item(&[
                Field {
                    name: "id",
                    kind: Kind::Text,
                    required: true,
                    summary: "The task id from task.json.",
                },
                Field {
                    name: "name",
                    kind: Kind::Text,
                    required: true,
                    summary: "The task name.",
                },
                Field {
                    name: "version",
                    kind: Kind::Text,
                    required: true,
                    summary: "The task version.",
                },
            ]),
        },
    ]
}
