//! Pipelines a test registers with the management command `devops pipeline create`, the runs a
//! client queues for them, and the tags on those runs' builds. A pipeline has no YAML and runs
//! nothing. See docs/services/azure-devops/pipelines.md.

mod runs;
mod tags;

use std::collections::BTreeMap;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Call, Field, Host, Kind, Manage, ManagementError, Operation, Output, Record, Reply, Response,
    routes,
};
use serde_json::{Map, Value, json};

use crate::projects::Projects;
use crate::protocol::{area_locations, error, json_response, organization_url};
use crate::shared::Shared;

routes! {
    /// A request from the released client's `PipelinesApi` or from a tag method of its `BuildApi`.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum PipelineRoute<'a> on DevOps {
        #[route(OPTIONS, "/{organization}/_apis/pipelines")]
        Locations { organization } = "devops.pipelines.locations",
        #[route(GET, "/{organization}/{projectId}/_apis/pipelines", operation = "Pipelines_List")]
        List { organization, projectId } = "devops.pipelines.list",
        #[route(GET, "/{organization}/{projectId}/_apis/pipelines/{pipelineId}", operation = "Pipelines_Get")]
        Get { organization, projectId, pipelineId } = "devops.pipelines.get",
        #[route(POST, "/{organization}/{projectId}/_apis/pipelines/{pipelineId}/runs", operation = "Runs_Run Pipeline")]
        CreateRun { organization, projectId, pipelineId } = "devops.pipelines.runs.create",
        #[route(GET, "/{organization}/{projectId}/_apis/pipelines/{pipelineId}/runs", operation = "Runs_List")]
        ListRuns { organization, projectId, pipelineId } = "devops.pipelines.runs.list",
        #[route(GET, "/{organization}/{projectId}/_apis/pipelines/{pipelineId}/runs/{runId}", operation = "Runs_Get")]
        GetRun { organization, projectId, pipelineId, runId } = "devops.pipelines.runs.get",
        #[route(OPTIONS, "/{organization}/_apis/build")]
        BuildLocations { organization } = "devops.pipelines.buildLocations",
        #[route(GET, "/{organization}/{projectId}/_apis/build/builds/{buildId}/tags", operation = "Tags_Get Build Tags")]
        ListTags { organization, projectId, buildId } = "devops.pipelines.tags.list",
        #[route(PUT, "/{organization}/{projectId}/_apis/build/builds/{buildId}/tags/{tag}", operation = "Tags_Add Build Tag")]
        AddTag { organization, projectId, buildId, tag } = "devops.pipelines.tags.add",
    }
}

#[derive(Debug)]
pub(crate) struct Pipelines {
    store: Shared<Database>,
    clock: ServiceClock,
}

#[derive(Clone, Debug, Default)]
struct Database {
    organizations: BTreeMap<String, Organization>,
}

/// Pipeline and run IDs count up from 1 in each organization. A run's ID is also its build's ID.
#[derive(Clone, Debug, Default)]
struct Organization {
    pipelines: BTreeMap<u64, Pipeline>,
    runs: BTreeMap<u64, runs::Run>,
}

#[derive(Clone, Debug)]
struct Pipeline {
    project: String,
    name: String,
}

/// The local URLs of one project's pipelines.
struct Urls {
    project: String,
}

impl Urls {
    fn new(organization_url: &str, project: &str) -> Self {
        Self {
            project: format!("{organization_url}{project}/"),
        }
    }

    fn pipeline(&self, id: u64) -> String {
        format!("{}_apis/pipelines/{id}", self.project)
    }

    fn pipeline_json(&self, id: u64, pipeline: &Pipeline) -> Value {
        let url = self.pipeline(id);
        json!({
            "id": id,
            "name": pipeline.name,
            "folder": "\\",
            "revision": 1,
            "url": url,
            "_links": {
                "self": { "href": url },
                "web": { "href": format!("{}_build/definition?definitionId={id}", self.project) },
            },
        })
    }
}

impl Pipelines {
    pub(crate) fn new(clock: ServiceClock) -> Self {
        Self {
            store: Shared::new(Database::default()),
            clock,
        }
    }

    /// Views `organization`, which is empty until a test registers a pipeline in it.
    fn read<T>(&self, organization: &str, view: impl FnOnce(&Organization) -> T) -> T {
        let db = self.store.read();
        let empty = Organization::default();
        view(db.organizations.get(organization).unwrap_or(&empty))
    }

    pub(crate) fn handle(&self, call: &Call<'_>, route: PipelineRoute<'_>) -> Response {
        match route {
            PipelineRoute::Locations { .. } => area_locations(
                "pipelines",
                &[
                    (
                        "28e1305e-2afe-47bf-abaf-cbb0e6a91988",
                        "pipelines",
                        "{project}/_apis/{resource}/{pipelineId}",
                        1,
                    ),
                    runs::LOCATION,
                ],
            ),
            PipelineRoute::List {
                organization,
                projectId,
            } => self.list_pipelines(call, organization, projectId),
            PipelineRoute::Get {
                organization,
                projectId,
                pipelineId,
            } => self.with_pipeline(
                call,
                organization,
                projectId,
                pipelineId,
                |_, id, pipeline, urls| {
                    json_response(StatusCode::OK, &urls.pipeline_json(id, pipeline))
                },
            ),
            PipelineRoute::CreateRun {
                organization,
                projectId,
                pipelineId,
            } => self.run_pipeline(call, route, organization, projectId, pipelineId),
            PipelineRoute::ListRuns {
                organization,
                projectId,
                pipelineId,
            } => self.list_runs(call, organization, projectId, pipelineId),
            PipelineRoute::GetRun {
                organization,
                projectId,
                pipelineId,
                runId,
            } => self.get_run(call, organization, projectId, pipelineId, runId),
            PipelineRoute::BuildLocations { .. } => tags::locations(),
            PipelineRoute::ListTags {
                organization,
                projectId,
                buildId,
            } => self.list_tags(organization, projectId, buildId),
            PipelineRoute::AddTag {
                organization,
                projectId,
                buildId,
                tag,
            } => self.add_tag(organization, projectId, buildId, tag),
        }
    }

    fn list_pipelines(&self, call: &Call<'_>, organization: &str, project: &str) -> Response {
        let urls = Urls::new(&organization_url(call), project);
        let mut values: Vec<_> = self.read(organization, |org| {
            org.pipelines
                .iter()
                .filter(|(_, pipeline)| pipeline.project == project)
                .map(|(id, pipeline)| urls.pipeline_json(*id, pipeline))
                .collect()
        });
        values.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
        json_response(
            StatusCode::OK,
            &json!({ "count": values.len(), "value": values }),
        )
    }

    /// Views the pipeline the route names in the route's project, or returns `404`.
    fn with_pipeline(
        &self,
        call: &Call<'_>,
        organization: &str,
        project: &str,
        pipeline: &str,
        view: impl FnOnce(&Organization, u64, &Pipeline, &Urls) -> Response,
    ) -> Response {
        let urls = Urls::new(&organization_url(call), project);
        self.read(organization, |org| {
            match number(pipeline)
                .and_then(|id| org.pipelines.get(&id).map(|pipeline| (id, pipeline)))
                .filter(|(_, pipeline)| pipeline.project == project)
            {
                Some((id, pipeline)) => view(org, id, pipeline, &urls),
                None => pipeline_missing(),
            }
        })
    }

    pub(crate) fn manage(
        &self,
        projects: &Projects,
        call: &Manage<'_>,
    ) -> Option<Result<Reply, ManagementError>> {
        let organization = call.text("organization").unwrap_or_default();
        let project = call.text("projectId").unwrap_or_default();
        Some(match call.operation {
            "devops.pipeline.create" => self.create(projects, call, organization, project),
            "devops.pipeline.run.complete" => self.complete(call, organization, project),
            _ => return None,
        })
    }

    fn create(
        &self,
        projects: &Projects,
        call: &Manage<'_>,
        organization: &str,
        project: &str,
    ) -> Result<Reply, ManagementError> {
        let name = call.text("name").unwrap_or_default().trim().to_owned();
        if name.is_empty() {
            return Err(ManagementError::invalid_input("Give the pipeline a name."));
        }
        // Only the listener creates projects, so without it no project ID could be right.
        if call.origins.get(Host::DevOps).is_none() {
            return Err(ManagementError::invalid_input(
                "Start Azure Double with --devops-port before creating a pipeline.",
            ));
        }
        if projects.metadata(organization, project).is_none() {
            return Err(ManagementError::not_found(format!(
                "No project with ID {project} exists in {organization}. Create it through the Projects REST API first."
            )));
        }
        let id = self.store.try_update(|db| {
            let org = db
                .organizations
                .entry(organization.to_owned())
                .or_default();
            if org
                .pipelines
                .values()
                .any(|pipeline| pipeline.project == project && pipeline.name == name)
            {
                return Err(ManagementError::new(
                    StatusCode::CONFLICT,
                    "PipelineExists",
                    format!("Project {project} already has a pipeline named '{name}'. Choose another name."),
                ));
            }
            let id = org.pipelines.keys().next_back().map_or(1, |last| last + 1);
            org.pipelines.insert(
                id,
                Pipeline {
                    project: project.to_owned(),
                    name: name.clone(),
                },
            );
            Ok(id)
        })?;
        let mut fields = Map::new();
        fields.insert("id".into(), json!(id));
        fields.insert("name".into(), json!(name));
        fields.insert("projectId".into(), json!(project));
        Ok(Reply::Item(Record {
            fields,
            version: None,
        }))
    }
}

/// A numeric path segment, or `None` when it isn't one.
fn number(text: &str) -> Option<u64> {
    text.parse().ok()
}

fn pipeline_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "PipelineNotFoundException",
        "No pipeline with this ID exists in this project.",
    )
}

const ORGANIZATION: Field = Field {
    name: "organization",
    kind: Kind::Text,
    required: true,
    summary: "The local Azure DevOps organization.",
};

const PROJECT: Field = Field {
    name: "projectId",
    kind: Kind::Text,
    required: true,
    summary: "The ID of a project created through the Projects REST API.",
};

/// A required management field.
const fn field(name: &'static str, kind: Kind, summary: &'static str) -> Field {
    Field {
        name,
        kind,
        required: true,
        summary,
    }
}

const CREATE_INPUT: &[Field] = &[
    ORGANIZATION,
    PROJECT,
    field(
        "name",
        Kind::Text,
        "The pipeline's name, unique in its project.",
    ),
];

const CREATE_OUTPUT: &[Field] = &[
    field("id", Kind::Integer, "The pipeline ID."),
    field("name", Kind::Text, "The pipeline's name."),
    field("projectId", Kind::Text, "The project the pipeline is in."),
];

pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation {
            id: "devops.pipeline.create",
            noun: "devops pipeline",
            verb: "create",
            summary: "Register a pipeline, with no YAML, whose runs a client queues through the Pipelines REST API.",
            method: Method::POST,
            path: "/devops/pipelines/{organization}/{projectId}",
            input: CREATE_INPUT,
            output: Output::Item(CREATE_OUTPUT),
        },
        runs::operation(),
    ]
}
