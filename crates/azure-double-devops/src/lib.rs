//! Experimental Azure DevOps project, Git and local PR-extension workflows.
//!
//! The provider serves only the operations in `docs/services/azure-devops/operations.md`. It does not establish
//! compatibility with the live service, implement Git transport, or implement real authorization.

use std::sync::Arc;

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_directory::Directory;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Call, Host, Manage, ManagementError, Operation, Provider, Reply, Response, Route,
};
use serde_json::json;

mod agent;
mod commits;
mod declaration;
mod evidence;
mod extensions;
mod git;
mod pipelines;
mod projects;
mod protocol;
mod pull_requests;
mod scenarios;
mod shared;

pub use declaration::declaration;
use projects::Projects;
use protocol::{error, json_response, project_not_found};

/// The Azure DevOps project provider. All state belongs to this provider instance.
#[derive(Debug)]
pub struct DevOps {
    agents: agent::Agents,
    projects: Projects,
    scenarios: scenarios::Scenarios,
    extensions: extensions::Extensions,
    git: git::Git,
    clock: ServiceClock,
    directory: Option<Arc<Directory>>,
    pipelines: pipelines::Pipelines,
}

impl DevOps {
    /// Starts with no projects and a test-controlled source of identifiers.
    #[must_use]
    pub fn new(randomness: Randomness) -> Self {
        Self::with_clock(randomness, ServiceClock::new())
    }

    /// Uses the instance's test-controlled clock for comment timestamps.
    #[must_use]
    pub fn with_clock(randomness: Randomness, clock: ServiceClock) -> Self {
        Self {
            agents: agent::Agents::new(randomness.clone(), clock.clone()),
            git: git::Git::new(&randomness, clock.clone()),
            projects: Projects::new(randomness),
            pipelines: pipelines::Pipelines::new(clock.clone()),
            scenarios: scenarios::Scenarios::new(clock.clone()),
            extensions: extensions::Extensions::new(),
            clock,
            directory: None,
        }
    }

    /// Also accepts a Microsoft Entra access token for Azure DevOps from a tenant in `directory`,
    /// checked on the service clock.
    #[must_use]
    pub fn with_directory(mut self, directory: Arc<Directory>) -> Self {
        self.directory = Some(directory);
        self
    }

    /// Replaces a project or repository name in the path with its ID, as Azure DevOps accepts
    /// either, or returns none when the path names neither.
    fn named_params(&self, call: &Call<'_>) -> Option<Vec<(&'static str, String)>> {
        let projects = self.projects.named_project_params(call);
        let call = &Call::new(
            call.route,
            projects.as_deref().unwrap_or(call.params),
            call.request,
            call.origins,
            call.gate,
        );
        self.named_repository_params(call).or(projects)
    }

    /// Serves the Git routes, which see the repositories and active pull requests of imported or
    /// created pull requests.
    fn handle_git(&self, call: &Call<'_>) -> Response {
        self.git.handle(&self.projects, &self.scenarios, call)
    }

    /// Replaces a repository name in the path with its ID. A segment that names no repository is
    /// left for the route to report as not found.
    fn named_repository_params(&self, call: &Call<'_>) -> Option<Vec<(&'static str, String)>> {
        let index = call
            .params
            .iter()
            .position(|(key, _)| *key == "repositoryId")?;
        let segment = &call.params[index].1;
        if self.git.holds(call) || self.scenarios.holds_repository(call) {
            return None;
        }
        let name = percent_encoding::percent_decode_str(segment)
            .decode_utf8()
            .ok()?;
        let id = self
            .git
            .id_by_name(call, &name)
            .or_else(|| self.scenarios.repository_id_by_name(call, &name))?;
        if id == *segment {
            return None;
        }
        let mut params = call.params.to_vec();
        params[index].1 = id;
        Some(params)
    }

    /// Lists the pull requests of a project that exists through the API or an imported fixture.
    fn project_pull_requests(&self, call: &Call<'_>) -> Response {
        let organization = call.param("organization").expect("organization");
        let project = call.param("projectId").expect("project");
        if self.projects.metadata(organization, project).is_none()
            && !self.scenarios.holds_project(call)
        {
            return project_not_found();
        }
        self.scenarios.list(call)
    }

    fn handle_projects(&self, call: &Call<'_>) -> Response {
        if let Err(response) = protocol::authorize(call, self.directory.as_deref(), &self.clock) {
            return response;
        }
        if let Err(response) = protocol::check_version(call) {
            return response;
        }
        let params = self.named_params(call);
        let call = &Call::new(
            call.route,
            params.as_deref().unwrap_or(call.params),
            call.request,
            call.origins,
            call.gate,
        );
        match call.route {
            "devops.locations" => protocol::locations(false),
            "devops.coreLocations" => protocol::locations(true),
            "devops.gitLocations" => protocol::git_locations(),
            "devops.policyLocations" => protocol::policy_locations(),
            "devops.pullRequest.byId" => self.scenarios.by_id(call),
            "devops.evaluations.list" => self.scenarios.evaluations(call),
            "devops.resourceAreas" => {
                let areas = protocol::resource_areas(call);
                let count = areas.len();
                json_response(StatusCode::OK, &json!({ "count": count, "value": areas }))
            }
            route if route.starts_with("devops.pipelines.") => self.pipelines.handle(call),
            "devops.projects.create" => self.projects.create(call),
            "devops.projects.list" => self.projects.list(call),
            "devops.projects.get" => self.projects.get(call),
            "devops.operations.get" => self.projects.operation(call),
            "devops.repositories.create"
            | "devops.repositories.list"
            | "devops.repositories.get"
            | "devops.refs.list"
            | "devops.refs.update"
            | "devops.pushes.create"
            | "devops.pushes.list"
            | "devops.pushes.get"
            | "devops.commits.get"
            | "devops.items.get" => self.handle_git(call),
            "devops.pullRequests.create" => match self.git.repository(call) {
                Ok(repository) => self.scenarios.create(&repository, call),
                Err(response) => response,
            },
            "devops.pullRequests.list" => match self.git.repository(call) {
                Err(response) if !self.scenarios.holds_repository(call) => response,
                _ => self.scenarios.list(call),
            },
            "devops.pullRequests.byProject" => self.project_pull_requests(call),
            route if PULL_REQUEST_ROUTES.contains(&route) => self.scenarios.handle(&self.git, call),
            _ => error(
                StatusCode::NOT_IMPLEMENTED,
                "UnsupportedOperation",
                call.route,
            ),
        }
    }
}

/// The routes that read or change one stored pull request.
const PULL_REQUEST_ROUTES: [&str; 22] = [
    "devops.pullRequest.get",
    "devops.pullRequest.update",
    "devops.statuses.list",
    "devops.statuses.create",
    "devops.statuses.update",
    "devops.labels.list",
    "devops.labels.create",
    "devops.label.delete",
    "devops.iterations.list",
    "devops.threads.get",
    "devops.threads.create",
    "devops.thread.get",
    "devops.thread.update",
    "devops.comments.create",
    "devops.comment.update",
    "devops.reviewers.reset",
    "devops.reviewer.flag",
    "devops.reviewers.list",
    "devops.reviewers.create",
    "devops.reviewer.get",
    "devops.reviewer.put",
    "devops.reviewer.delete",
];

/// The routes that serve the files of an installed extension.
fn extension_asset_routes() -> [(&'static str, Method, &'static str); 3] {
    [
        (
            "devops.extension.asset",
            Method::GET,
            "/{organization}/_extensions/{publisher}/{extension}/{version}/{folder}/{asset}",
        ),
        (
            "devops.extension.nestedAsset",
            Method::GET,
            "/{organization}/_extensions/{publisher}/{extension}/{version}/{folder}/{subfolder}/{asset}",
        ),
        (
            "devops.extension.rootAsset",
            Method::GET,
            "/{organization}/_extensions/{publisher}/{extension}/{version}/{asset}",
        ),
    ]
}

/// The routes that update a pull request, write its statuses, and read or write its labels.
const PULL_REQUEST_UPDATES: [(&str, Method, &str); 6] = [
    (
        "devops.pullRequest.update",
        Method::PATCH,
        "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}",
    ),
    (
        "devops.statuses.create",
        Method::POST,
        "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses",
    ),
    (
        "devops.statuses.update",
        Method::PATCH,
        "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses",
    ),
    (
        "devops.labels.list",
        Method::GET,
        "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels",
    ),
    (
        "devops.labels.create",
        Method::POST,
        "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels",
    ),
    (
        "devops.label.delete",
        Method::DELETE,
        "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/labels/{labelIdOrName}",
    ),
];

impl Provider for DevOps {
    fn routes(&self) -> Vec<Route> {
        let mut routes: Vec<_> = [
            (
                "devops.locations",
                Method::OPTIONS,
                "/{organization}/_apis/Location",
            ),
            (
                "devops.coreLocations",
                Method::OPTIONS,
                "/{organization}/_apis/core",
            ),
            ("devops.gitLocations", Method::OPTIONS, "/{organization}/_apis/git"),
            ("devops.policyLocations", Method::OPTIONS, "/{organization}/_apis/policy"),
            (
                "devops.resourceAreas",
                Method::GET,
                "/{organization}/_apis/resourceAreas",
            ),
            (
                "devops.projects.create",
                Method::POST,
                "/{organization}/_apis/projects",
            ),
            (
                "devops.projects.list",
                Method::GET,
                "/{organization}/_apis/projects",
            ),
            (
                "devops.projects.get",
                Method::GET,
                "/{organization}/_apis/projects/{projectId}",
            ),
            (
                "devops.operations.get",
                Method::GET,
                "/{organization}/_apis/operations/{operationId}",
            ),
            ("devops.pullRequest.get", Method::GET,
                "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}"),
            ("devops.pullRequest.byId", Method::GET, "/{organization}/{projectId}/_apis/git/pullRequests/{pullRequestId}"),
            ("devops.pullRequests.byProject", Method::GET, "/{organization}/{projectId}/_apis/git/pullRequests"),
            ("devops.statuses.list", Method::GET,
                "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/statuses"),
            ("devops.iterations.list", Method::GET,
                "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/iterations"),
            ("devops.evaluations.list", Method::GET, "/{organization}/{projectId}/_apis/policy/evaluations"),
            ("devops.repositories.create", Method::POST, "/{organization}/{projectId}/_apis/git/repositories"),
            ("devops.repositories.list", Method::GET, "/{organization}/{projectId}/_apis/git/repositories"),
            ("devops.repositories.get", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}"),
            ("devops.refs.list", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/refs"),
            ("devops.refs.update", Method::POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/refs"),
            ("devops.pushes.create", Method::POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pushes"),
            ("devops.pushes.list", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pushes"),
            ("devops.pushes.get", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pushes/{pushId}"),
            ("devops.commits.get", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/commits/{commitId}"),
            ("devops.items.get", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/items"),
            ("devops.pullRequests.create", Method::POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests"),
            ("devops.pullRequests.list", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests"),
            ("devops.reviewers.list", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers"),
            ("devops.reviewers.create", Method::POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers"),
            ("devops.reviewer.get", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}"),
            ("devops.reviewer.put", Method::PUT, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}"),
            ("devops.reviewer.delete", Method::DELETE, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}"),
            ("devops.threads.get", Method::GET,
                "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads"),
            ("devops.threads.create", Method::POST,
                "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads"),
            ("devops.thread.get", Method::GET, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}"),
            ("devops.thread.update", Method::PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}"),
            ("devops.comments.create", Method::POST, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}/comments"),
            ("devops.comment.update", Method::PATCH, "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/threads/{threadId}/comments/{commentId}"),
            ("devops.reviewers.reset", Method::PATCH,
                "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers"),
            ("devops.reviewer.flag", Method::PATCH,
                "/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}"),
        ]
        .into_iter()
        .chain(extension_asset_routes())
        .chain(PULL_REQUEST_UPDATES)
        .map(|(id, method, path)| Route {
            id,
            method,
            path,
            operation: None,
            host: Host::DevOps,
        })
        .collect();
        routes.extend([Route {
            id: "devops.local.context",
            method: Method::GET,
            host: Host::Portal,
            path: "/api/devops/context/{organization}/{projectId}/{repositoryId}/{pullRequestId}",
            operation: None,
        }]);
        routes.extend(agent::routes().into_iter().chain(pipelines::routes()));
        routes
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if let Some(response) = self.agents.handle(call) {
            return response;
        }
        match call.route {
            "devops.extension.asset"
            | "devops.extension.rootAsset"
            | "devops.extension.nestedAsset" => self.extensions.asset(call),
            "devops.local.context" => match self.scenarios.context(call) {
                Some(mut context) => {
                    context["extensions"] = self.extensions.project_extensions(call);
                    json_response(StatusCode::OK, &context)
                }
                None => error(
                    StatusCode::NOT_FOUND,
                    "LocalScenarioNotFound",
                    "Create a local PR through the Git API, or import a fixture with 'azure-double devops scenario import'.",
                ),
            },
            _ => self.handle_projects(call),
        }
    }

    fn management(&self) -> Vec<Operation> {
        vec![
            scenarios::operation(),
            scenarios::show_operation(),
            extensions::operation(),
            extensions::list_operation(),
            extensions::feature_operation(),
        ]
        .into_iter()
        .chain(agent::operations())
        .chain(pipelines::operations())
        .collect()
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[
            "devops.scenario.import",
            "devops.extension.install",
            "devops.extension-feature.set",
            "devops.job.queue",
            "devops.task.install",
            "devops.pipeline.create",
            "devops.pipeline.run.complete",
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if let Some(reply) = self.agents.manage(call) {
            return reply;
        }
        if let Some(reply) = self.pipelines.manage(&self.projects, call) {
            return reply;
        }
        match call.operation {
            "devops.extension.install" => self.extensions.install(call),
            "devops.extension.list" => Ok(self.extensions.list_managed(call)),
            "devops.extension-feature.set" => self.extensions.set_feature(&self.projects, call),
            "devops.scenario.show" => self.scenarios.show(call),
            "devops.scenario.import" => self.scenarios.import(&self.projects, &self.git, call),
            _ => Err(ManagementError::new(
                StatusCode::NOT_FOUND,
                "UnknownOperation",
                format!("Unknown DevOps management operation '{}'.", call.operation),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use azure_double_ambient::{Randomness, ServiceClock};
    use azure_double_provider::http::{self, Method, StatusCode};
    use azure_double_provider::{
        Bytes, Call, Gate, Host, Manage, Origins, Provider, Request, Response,
    };
    use serde_json::{Map, Value, json};

    use super::{DevOps, scenarios::Scenarios};

    type Hook = Box<dyn FnOnce()>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// The pull request store's yield point: runs the armed request once, at the first point
    /// reached.
    fn interleave() {
        if let Some(then) = HOOK.with(|hook| hook.borrow_mut().take()) {
            then();
        }
    }

    /// Runs `then` at the next yield point of the pull request store.
    fn arm(then: impl FnOnce() + 'static) {
        HOOK.with(|hook| *hook.borrow_mut() = Some(Box::new(then)));
    }

    const PROJECT: [(&str, &str); 1] = [("organization", "contoso")];

    /// Sends one request to the provider and returns the status and the JSON body.
    fn send(
        provider: &DevOps,
        route: &'static str,
        method: Method,
        params: &[(&'static str, &str)],
        body: &Value,
    ) -> (StatusCode, Value) {
        let params: Vec<_> = params
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()))
            .collect();
        let request: Request = http::Request::builder()
            .method(method)
            .uri("/?api-version=7.1")
            .header("authorization", "Bearer azure-double-local")
            .body(Bytes::from(body.to_string()))
            .expect("the request is valid");
        let origins = Origins::new(vec![(Host::DevOps, "http://devops.test/".to_owned())]);
        let gate = Gate::standard();
        let response: Response =
            provider.handle(&Call::new(route, &params, &request, &origins, &gate));
        let body = serde_json::from_slice(response.body()).unwrap_or(Value::Null);
        (response.status(), body)
    }

    /// A project with a repository whose `topic` branch is at the head of `main`, and an active
    /// pull request from one to the other. Returns the parameters of the pull request's routes.
    fn pull_request(provider: &DevOps) -> Vec<(&'static str, String)> {
        let project = json!({"name": "demo", "capabilities": {
            "versioncontrol": {"sourceControlType": "Git"},
            "processTemplate": {"templateTypeId": "6b724908-ef14-45cf-84f8-768b5384da45"},
        }});
        let (status, created) = send(
            provider,
            "devops.projects.create",
            Method::POST,
            &PROJECT,
            &project,
        );
        assert_eq!(status, StatusCode::ACCEPTED, "{created}");
        let (_status, projects) = send(
            provider,
            "devops.projects.list",
            Method::GET,
            &PROJECT,
            &Value::Null,
        );
        let project = projects["value"][0]["id"]
            .as_str()
            .expect("a project")
            .to_owned();
        let mut params = vec![("organization", "contoso"), ("projectId", project.as_str())];
        let (_status, repository) = send(
            provider,
            "devops.repositories.create",
            Method::POST,
            &params,
            &json!({"name": "repo"}),
        );
        let repository = repository["id"].as_str().expect("a repository").to_owned();
        params.push(("repositoryId", repository.as_str()));
        let zero = "0".repeat(40);
        let (_status, push) = send(
            provider,
            "devops.pushes.create",
            Method::POST,
            &params,
            &json!({
                "refUpdates": [{"name": "refs/heads/main", "oldObjectId": zero}],
                "commits": [{"comment": "First", "changes": [{"changeType": "add",
                    "item": {"path": "/a.txt"},
                    "newContent": {"content": "a", "contentType": "rawtext"}}]}],
            }),
        );
        let head = push["commits"][0]["commitId"].clone();
        send(
            provider,
            "devops.refs.update",
            Method::POST,
            &params,
            &json!([{"name": "refs/heads/topic", "oldObjectId": zero, "newObjectId": head}]),
        );
        let (status, created) = send(
            provider,
            "devops.pullRequests.create",
            Method::POST,
            &params,
            &json!({"title": "Topic", "sourceRefName": "refs/heads/topic",
                "targetRefName": "refs/heads/main"}),
        );
        assert_eq!(status, StatusCode::CREATED, "{created}");
        let number = created["pullRequestId"].to_string();
        params.push(("pullRequestId", number.as_str()));
        params
            .into_iter()
            .map(|(name, value)| (name, value.to_owned()))
            .collect()
    }

    /// An abandon that lands between a completion's read and its write wins: the completion is
    /// refused, and the source branch it would have deleted stays.
    #[test]
    fn a_completion_that_an_abandon_overtakes_keeps_the_source_branch() {
        let mut provider = DevOps::new(Randomness::from_seed(1));
        provider.scenarios = Scenarios::with_yield_point(ServiceClock::new(), interleave);
        let provider = Rc::new(provider);
        let params = pull_request(&provider);
        let params: Vec<_> = params
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let abandoned = Rc::new(RefCell::new(None));
        let (during, result) = (Rc::clone(&provider), Rc::clone(&abandoned));
        let owned: Vec<_> = params
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()))
            .collect();
        arm(move || {
            let params: Vec<_> = owned
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            *result.borrow_mut() = Some(send(
                &during,
                "devops.pullRequest.update",
                Method::PATCH,
                &params,
                &json!({"status": "abandoned"}),
            ));
        });
        let (status, body) = send(
            &provider,
            "devops.pullRequest.update",
            Method::PATCH,
            &params,
            &json!({"status": "completed", "completionOptions": {"deleteSourceBranch": true}}),
        );
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        let (status, body) = abandoned.borrow_mut().take().expect("the abandon ran");
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_status, refs) = send(
            &provider,
            "devops.refs.list",
            Method::GET,
            &params[..3],
            &Value::Null,
        );
        assert!(
            refs["value"]
                .as_array()
                .expect("refs")
                .iter()
                .any(|branch| branch["name"] == "refs/heads/topic"),
            "{refs}"
        );
    }

    #[test]
    fn unknown_management_operation_does_not_dispatch_to_import() {
        let provider = DevOps::new(Randomness::new());
        let input = Map::new();
        let origins = Origins::new(Vec::new());
        let result = provider.manage(&Manage {
            operation: "devops.scenario.typo",
            input: &input,
            if_match: None,
            origins: &origins,
        });
        let Err(error) = result else {
            panic!("an unknown operation must fail");
        };
        assert_eq!(error.status, StatusCode::NOT_FOUND);
        assert_eq!(error.code, "UnknownOperation");
    }
}
