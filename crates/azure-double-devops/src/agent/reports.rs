//! What the worker reports while it runs a job: timeline records, the live console feed, logs,
//! and the completion event. A completed job accepts no more reports.

use std::sync::Arc;

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Bytes, Call, Response, routes};
use serde_json::{Value, json};

use super::{Agents, Job, bad_request};
use crate::protocol::{error, input, json_response, organization_url, unsupported};

routes! {
    /// A report from the worker on the job it runs.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum ReportRoute<'a> on DevOps {
        #[route(PATCH, "/{organization}/{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/timelines/{timelineId}/records", operation = "Records_Update")]
        UpdateRecords { organization, scopeIdentifier, hubName, planId, timelineId } = "devops.agent.records.update",
        #[route(POST, "/{organization}/{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/timelines/{timelineId}/records/{recordId}/feed")]
        AppendFeed { organization, scopeIdentifier, hubName, planId, timelineId, recordId } = "devops.agent.feed",
        #[route(POST, "/{organization}/{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/logs", operation = "Logs_Create")]
        CreateLog { organization, scopeIdentifier, hubName, planId } = "devops.agent.logs.create",
        #[route(POST, "/{organization}/{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/logs/{logId}", operation = "Logs_Append Log Content")]
        AppendLog { organization, scopeIdentifier, hubName, planId, logId } = "devops.agent.logs.append",
        #[route(POST, "/{organization}/{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}/events", operation = "Events_Post Event")]
        SendEvent { organization, scopeIdentifier, hubName, planId } = "devops.agent.events",
    }
}

/// A report the worker sent, read from its request body.
enum Report {
    Records(Vec<Value>),
    Feed(Vec<String>),
    Log(Value),
    Append(Bytes),
    Completed(String),
}

impl Report {
    fn read(route: ReportRoute<'_>, call: &Call<'_>) -> Result<Self, Response> {
        match route {
            ReportRoute::UpdateRecords { .. } => {
                let body: Value = input(call, route.id())?;
                let records = list(&body)?;
                if records.iter().any(|record| !record["id"].is_string()) {
                    return Err(bad_request("Each timeline record needs a string id."));
                }
                Ok(Self::Records(records.clone()))
            }
            ReportRoute::AppendFeed { .. } => list(&input(call, route.id())?)?
                .iter()
                .map(|line| line.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .map(Self::Feed)
                .ok_or_else(|| bad_request("Each feed line must be a string.")),
            ReportRoute::CreateLog { .. } => {
                let body: Value = input(call, route.id())?;
                if !body["path"].is_string() {
                    return Err(bad_request("A log needs a string path."));
                }
                Ok(Self::Log(body["path"].clone()))
            }
            ReportRoute::AppendLog { .. } => Ok(Self::Append(call.request.body().clone())),
            ReportRoute::SendEvent { .. } => {
                let body: Value = input(call, route.id())?;
                if body["name"] != "JobCompleted" {
                    return Err(unsupported(&format!(
                        "Only the JobCompleted plan event is implemented, not {}.",
                        body["name"].as_str().unwrap_or("an event without a name")
                    )));
                }
                body["result"]
                    .as_str()
                    .map(|result| Self::Completed(result.to_owned()))
                    .ok_or_else(|| bad_request("A JobCompleted event needs a result."))
            }
        }
    }
}

/// The records or lines in the body of a report.
fn list(body: &Value) -> Result<&Vec<Value>, Response> {
    body["value"]
        .as_array()
        .ok_or_else(|| bad_request("The request body must hold a value array."))
}

enum Refusal {
    Missing,
    Finished,
}

impl Job {
    /// Merges the records the worker sent into the timeline, and answers with the merged ones.
    fn update_records(&mut self, records: &[Value]) -> Value {
        for record in records {
            let key = record["id"].as_str().unwrap_or_default().to_owned();
            let entry = self.records.entry(key).or_insert_with(|| json!({}));
            for (name, field) in record.as_object().into_iter().flatten() {
                if !field.is_null() {
                    entry[name] = field.clone();
                }
            }
        }
        let updated: Vec<_> = records
            .iter()
            .filter_map(|r| self.records.get(r["id"].as_str().unwrap_or_default()))
            .cloned()
            .collect();
        json!({ "count": updated.len(), "value": updated })
    }
}

impl Agents {
    pub(super) fn job_call(
        &self,
        route: ReportRoute<'_>,
        call: &Call<'_>,
        organization: &str,
        request: u64,
    ) -> Response {
        let report = match Report::read(route, call) {
            Ok(report) => report,
            Err(refusal) => return refusal,
        };
        let plan = call.param("planId").unwrap_or_default().to_owned();
        let hub = call.param("hubName").unwrap_or_default().to_owned();
        let (timeline, log) = match route {
            ReportRoute::UpdateRecords { timelineId, .. }
            | ReportRoute::AppendFeed { timelineId, .. } => (Some(timelineId), None),
            ReportRoute::AppendLog { logId, .. } => (None, logId.parse::<u64>().ok()),
            ReportRoute::CreateLog { .. } | ReportRoute::SendEvent { .. } => (None, None),
        };
        let url = organization_url(call);
        let answer = self.store.try_update(|db| {
            let id = matches!(report, Report::Log(_)).then(|| db.id());
            let job = db
                .organization(organization)
                .jobs
                .get_mut(&request)
                .filter(|job| job.plan.eq_ignore_ascii_case(&plan))
                .filter(|job| {
                    timeline.is_none_or(|timeline| job.timeline.eq_ignore_ascii_case(timeline))
                })
                .ok_or(Refusal::Missing)?;
            if job.result.is_some() {
                return Err(Refusal::Finished);
            }
            Ok(match &report {
                Report::Records(records) => job.update_records(records),
                Report::Feed(lines) => {
                    job.feed.extend_from_slice(lines);
                    Value::Null
                }
                Report::Log(path) => {
                    let id = id.expect("a new log has an id");
                    job.logs.insert(id, Arc::default());
                    json!({
                        "id": id,
                        "path": path,
                        "lineCount": 0,
                        "url": format!("{url}{}/_apis/distributedtask/hubs/{hub}/plans/{plan}/logs/{id}", job.project),
                    })
                }
                Report::Append(bytes) => {
                    let id = log.ok_or(Refusal::Missing)?;
                    let text = Arc::make_mut(job.logs.get_mut(&id).ok_or(Refusal::Missing)?);
                    text.push_str(&String::from_utf8_lossy(bytes));
                    json!({ "id": id, "path": format!("logs/{id}"), "lineCount": text.lines().count() })
                }
                Report::Completed(result) => {
                    job.result = Some(result.clone());
                    Value::Null
                }
            })
        });
        match answer {
            Err(Refusal::Missing) => error(
                StatusCode::NOT_FOUND,
                "TaskOrchestrationPlanNotFoundException",
                "The plan, timeline or log doesn't exist for this job.",
            ),
            Err(Refusal::Finished) => error(
                StatusCode::CONFLICT,
                "TaskOrchestrationPlanTerminatedException",
                "The job has completed, so its timeline, logs and result don't change.",
            ),
            Ok(Value::Null) => Response::new(Bytes::new()),
            Ok(value) => json_response(StatusCode::OK, &value),
        }
    }
}
