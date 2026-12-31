//! Self-hosted agent pools: registration, the listener's OAuth token, sessions, job messages,
//! and the job's timeline, logs and completion event, as the released Azure Pipelines agent
//! 5.282.0 sends them. See docs/services/azure-devops/agents.md.

mod jobs;
mod registration;
mod reports;

use registration::{locations, pools};
use reports::ReportRoute;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::Arc;

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use azure_double_provider::http::{HeaderValue, StatusCode};
use azure_double_provider::{
    Call, Manage, ManagementError, Operation, Reply, Response, Route, routes,
};
use serde_json::{Map, Value, json};

use crate::protocol::{basic_marker, error, service_time};
use crate::shared::Shared;

const POOL_ID: u64 = 1;
const TOKEN_LIFETIME: i64 = 3600;
/// The one personal access token the agent routes accept, so a real one is never taken.
const MARKER: &str = "azure-double-local";
/// How long a renewal locks a job request for its agent.
const LOCK_SECONDS: i64 = 300;
/// How far ahead of the service clock an agent's client assertion may start.
const CLOCK_SKEW_SECONDS: i64 = 300;

routes! {
    /// A request from the agent.
    #[derive(Clone, Copy, Debug)]
    enum AgentRoute<'a> on DevOps {
        #[route(GET, "/{organization}/_apis/connectionData")]
        ConnectionData { organization } = "devops.agent.connectionData",
        #[route(OPTIONS, "/{organization}/_apis/")]
        Locations { organization } = "devops.agent.locations",
        #[route(POST, "/{organization}/_apis/oauth2/token")]
        Token { organization } = "devops.agent.token",
        #[route(GET, "/{organization}/_apis/distributedtask/pools", operation = "Pools_Get Agent Pools")]
        Pools { organization } = "devops.agent.pools",
        #[route(GET, "/{organization}/_apis/distributedtask/pools/{poolId}/agents", operation = "Agents_List")]
        ListAgents { organization, poolId } = "devops.agent.agents.list",
        #[route(POST, "/{organization}/_apis/distributedtask/pools/{poolId}/agents", operation = "Agents_Add")]
        AddAgent { organization, poolId } = "devops.agent.agents.add",
        #[route(POST, "/{organization}/_apis/distributedtask/pools/{poolId}/sessions")]
        CreateSession { organization, poolId } = "devops.agent.sessions.create",
        #[route(DELETE, "/{organization}/_apis/distributedtask/pools/{poolId}/sessions/{sessionId}")]
        DeleteSession { organization, poolId, sessionId } = "devops.agent.sessions.delete",
        #[route(GET, "/{organization}/_apis/distributedtask/pools/{poolId}/messages")]
        GetMessage { organization, poolId } = "devops.agent.messages.get",
        #[route(DELETE, "/{organization}/_apis/distributedtask/pools/{poolId}/messages/{messageId}")]
        DeleteMessage { organization, poolId, messageId } = "devops.agent.messages.delete",
        #[route(PATCH, "/{organization}/_apis/distributedtask/pools/{poolId}/jobrequests/{requestId}")]
        UpdateRequest { organization, poolId, requestId } = "devops.agent.requests.update",
        #[route(GET, "/{organization}/_apis/distributedtask/tasks/{taskId}")]
        GetTask { organization, taskId } = "devops.agent.tasks.get",
        #[route(GET, "/{organization}/_apis/distributedtask/tasks/{taskId}/{versionString}")]
        GetTaskVersion { organization, taskId, versionString } = "devops.agent.tasks.zip",
    }
}

/// The routes the agent and its worker call.
pub(crate) fn routes() -> Vec<Route> {
    [AgentRoute::routes(), ReportRoute::routes()].concat()
}

#[derive(Debug)]
pub(crate) struct Agents {
    store: Shared<Database>,
    clock: ServiceClock,
}

#[derive(Clone, Debug)]
struct Database {
    randomness: Randomness,
    next: u64,
    organizations: BTreeMap<String, Organization>,
}

#[derive(Clone, Debug, Default)]
struct Organization {
    id: String,
    agents: BTreeMap<u64, Agent>,
    tokens: BTreeMap<String, Grant>,
    sessions: BTreeMap<String, u64>,
    jobs: BTreeMap<u64, Job>,
    tasks: BTreeMap<String, Arc<Vec<u8>>>,
}

#[derive(Clone, Debug)]
struct Agent {
    record: Value,
    client_id: String,
    modulus: Vec<u8>,
    exponent: Vec<u8>,
}

/// A token the organization issued, refused from `expires` on, in service time.
#[derive(Clone, Copy, Debug)]
struct Grant {
    holder: Holder,
    expires: i64,
}

impl Grant {
    fn new(holder: Holder, now: i64) -> Self {
        Self {
            holder,
            expires: now + TOKEN_LIFETIME,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Holder {
    Listener(u64),
    Job(u64),
}

#[derive(Clone, Debug)]
struct Job {
    project: String,
    plan: String,
    timeline: String,
    id: String,
    step: String,
    script: String,
    agent: Option<u64>,
    delivered: bool,
    acknowledged: bool,
    token: Option<String>,
    result: Option<String>,
    feed: Vec<String>,
    records: BTreeMap<String, Value>,
    logs: BTreeMap<u64, Arc<String>>,
}

impl Job {
    fn summary(&self, request: u64) -> Map<String, Value> {
        let records: Vec<_> = self.records.values().cloned().collect();
        let log: String = self.logs.values().map(|text| text.as_str()).collect();
        let state = match (&self.result, self.delivered) {
            (Some(_), _) => "completed",
            (None, true) => "inProgress",
            (None, false) => "queued",
        };
        json!({
            "requestId": request,
            "jobId": self.id,
            "planId": self.plan,
            "timelineId": self.timeline,
            "script": self.script,
            "state": state,
            "result": self.result,
            "feed": self.feed,
            "records": records,
            "log": log,
        })
        .as_object()
        .expect("a job is an object")
        .clone()
    }
}

impl Database {
    fn guid(&mut self) -> String {
        self.randomness.next_guid().to_string()
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn organization(&mut self, name: &str) -> &mut Organization {
        if !self.organizations.contains_key(name) {
            let id = self.guid();
            self.organizations.insert(
                name.to_owned(),
                Organization {
                    id,
                    ..Organization::default()
                },
            );
        }
        self.organizations.get_mut(name).expect("inserted above")
    }
}

enum Caller {
    Basic,
    Token(Holder),
}

impl Agents {
    pub(crate) fn new(randomness: Randomness, clock: ServiceClock) -> Self {
        let store = Shared::new(Database {
            randomness,
            next: 0,
            organizations: BTreeMap::new(),
        });
        Self { store, clock }
    }

    fn update<T>(&self, change: impl Fn(&mut Database) -> T) -> T {
        match self.store.try_update(|db| Ok::<T, Infallible>(change(db))) {
            Ok(out) => out,
            Err(never) => match never {},
        }
    }

    fn read<T>(&self, organization: &str, view: impl FnOnce(&Organization) -> T) -> Option<T> {
        self.store.read().organizations.get(organization).map(view)
    }

    /// Answers a call to one of [`routes`], or `None` when the route isn't one of them.
    pub(crate) fn handle(&self, call: &Call<'_>) -> Option<Response> {
        if let Some(route) = ReportRoute::of(call) {
            return Some(self.report(call, route));
        }
        AgentRoute::of(call).map(|route| self.answer(call, route))
    }

    fn answer(&self, call: &Call<'_>, route: AgentRoute<'_>) -> Response {
        let organization = call.param("organization").expect("every route captures it");
        match (route, self.caller(call, organization)) {
            // A token request proves who sends it with the assertion in its body.
            (AgentRoute::Token { .. }, _) => self.token(call, organization),
            (_, Err(refusal)) => refusal,
            (AgentRoute::ConnectionData { .. }, Ok(_)) => self.connection_data(call, organization),
            (AgentRoute::Locations { .. }, Ok(_)) => locations(),
            (AgentRoute::Pools { .. }, Ok(_)) => pools(call),
            (AgentRoute::ListAgents { poolId, .. }, Ok(_)) => {
                self.list_agents(call, organization, poolId)
            }
            (AgentRoute::GetTask { taskId, .. }, Ok(_)) => {
                self.task(call, organization, taskId, None)
            }
            (
                AgentRoute::GetTaskVersion {
                    taskId,
                    versionString,
                    ..
                },
                Ok(_),
            ) => self.task(call, organization, taskId, Some(versionString)),
            (AgentRoute::AddAgent { poolId, .. }, Ok(Caller::Basic)) => {
                self.add_agent(call, organization, poolId)
            }
            (AgentRoute::CreateSession { .. }, Ok(Caller::Token(Holder::Listener(agent)))) => {
                self.create_session(call, organization, agent)
            }
            (
                AgentRoute::DeleteSession { sessionId, .. },
                Ok(Caller::Token(Holder::Listener(agent))),
            ) => self.delete_session(organization, agent, sessionId),
            (AgentRoute::GetMessage { .. }, Ok(Caller::Token(Holder::Listener(agent)))) => {
                self.message(call, organization, agent)
            }
            (
                AgentRoute::DeleteMessage { messageId, .. },
                Ok(Caller::Token(Holder::Listener(agent))),
            ) => self.acknowledge(call, organization, agent, messageId),
            (
                AgentRoute::UpdateRequest { requestId, .. },
                Ok(Caller::Token(Holder::Listener(agent))),
            ) => self.update_request(call, organization, agent, requestId),
            (AgentRoute::AddAgent { .. }, Ok(Caller::Token(_)))
            | (
                AgentRoute::CreateSession { .. }
                | AgentRoute::DeleteSession { .. }
                | AgentRoute::GetMessage { .. }
                | AgentRoute::DeleteMessage { .. }
                | AgentRoute::UpdateRequest { .. },
                Ok(Caller::Basic | Caller::Token(Holder::Job(_))),
            ) => forbidden(),
        }
    }

    fn report(&self, call: &Call<'_>, route: ReportRoute<'_>) -> Response {
        let organization = call.param("organization").expect("every route captures it");
        match self.caller(call, organization) {
            Ok(Caller::Token(Holder::Job(request))) => {
                self.job_call(route, call, organization, request)
            }
            Ok(_) => forbidden(),
            Err(refusal) => refusal,
        }
    }

    fn caller(&self, call: &Call<'_>, organization: &str) -> Result<Caller, Response> {
        let header = call
            .request
            .headers()
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if basic_marker(header, MARKER) {
            return Ok(Caller::Basic);
        }
        if let Some(token) = header.strip_prefix("Bearer ")
            && let Some(Some(grant)) =
                self.read(organization, |org| org.tokens.get(token.trim()).copied())
            && service_time(&self.clock).is_ok_and(|(_, now)| now < grant.expires)
        {
            return Ok(Caller::Token(grant.holder));
        }
        let mut response = error(
            StatusCode::UNAUTHORIZED,
            "UnauthorizedRequestException",
            "Send the fictional personal access token 'azure-double-local' with Basic authentication, or a token this organization issued. Never send a real token.",
        );
        response
            .headers_mut()
            .append(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        response.headers_mut().append(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"Azure Double\""),
        );
        Err(response)
    }

    pub(crate) fn manage(&self, call: &Manage<'_>) -> Option<Result<Reply, ManagementError>> {
        let organization = call.text("organization").unwrap_or_default();
        Some(match call.operation {
            "devops.job.queue" => self.queue(call, organization),
            "devops.job.show" => self.show(call, organization),
            "devops.task.install" => self.install(call, organization),
            _ => return None,
        })
    }
}

pub(crate) fn operations() -> Vec<Operation> {
    jobs::operations()
}

fn bad_request(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "InvalidRequest", message)
}

fn forbidden() -> Response {
    error(
        StatusCode::FORBIDDEN,
        "AccessDeniedException",
        "This token doesn't grant this request.",
    )
}

#[cfg(test)]
mod tests {
    use azure_double_ambient::{Randomness, ServiceClock};

    use super::{Agents, Holder};

    #[test]
    fn the_same_seed_issues_different_access_tokens() {
        let token = || {
            Agents::new(Randomness::from_seed(42), ServiceClock::new())
                .grant("contoso", Holder::Listener(1), 0)
                .expect("the operating system has random bytes")
        };
        assert_ne!(token(), token());
    }
}
