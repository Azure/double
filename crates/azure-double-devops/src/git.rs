//! Stateful repository metadata, branch refs, pushes and commit snapshots.

use std::collections::BTreeMap;

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{Call, Response};
use azure_double_state::{Precondition, Store};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commits::{self, Commit, RefUpdate, ZERO};
use crate::projects::Projects;
use crate::protocol::{
    decoded_query, error, input, json_response, organization_url, query, unsupported,
};

const KEY: &str = "git";

#[derive(Debug)]
pub(crate) struct Git {
    store: Store<Database>,
    clock: ServiceClock,
}

#[derive(Clone, Debug)]
struct Database {
    randomness: Randomness,
    projects: BTreeMap<String, BTreeMap<String, Repository>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Repository {
    pub(crate) metadata: Value,
    pub(crate) refs: BTreeMap<String, String>,
    pub(crate) commits: BTreeMap<String, Commit>,
    pub(crate) pushes: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    project: Option<Project>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    id: String,
}

impl Git {
    pub(crate) fn new(randomness: &Randomness, clock: ServiceClock) -> Self {
        let store = Store::new();
        let _ = store.put(
            KEY,
            Database {
                randomness: Randomness::from_seed(randomness.seed().wrapping_add(1)),
                projects: BTreeMap::new(),
            },
            Precondition::Absent,
        );
        Self { store, clock }
    }

    pub(crate) fn repository(&self, call: &Call<'_>) -> Result<Repository, Response> {
        let current = self.store.get(KEY).expect("Git state is initialized");
        find(&current.value, call).cloned()
    }

    pub(crate) fn handle(&self, projects: &Projects, call: &Call<'_>) -> Response {
        let organization = call.param("organization").expect("organization");
        let project_id = call.param("projectId").expect("project");
        let Some(project) = projects.metadata(organization, project_id) else {
            return error(
                StatusCode::NOT_FOUND,
                "ProjectNotFound",
                "No project with this ID exists in this organization.",
            );
        };
        if call.request.method() == Method::GET {
            let current = self.store.get(KEY).expect("Git state is initialized");
            if call.route == "devops.repositories.list" {
                let values: Vec<_> = current
                    .value
                    .projects
                    .get(&project_key(call))
                    .into_iter()
                    .flat_map(|repos| repos.values())
                    .map(|repo| repo.metadata.clone())
                    .collect();
                return json_response(
                    StatusCode::OK,
                    &json!({ "count": values.len(), "value": values }),
                );
            }
            return match find(&current.value, call).and_then(|repo| read(repo, call)) {
                Ok(value) => json_response(StatusCode::OK, &value),
                Err(response) => response,
            };
        }
        loop {
            let current = self.store.get(KEY).expect("Git state is initialized");
            let mut next = (*current.value).clone();
            let result = if call.route == "devops.repositories.create" {
                create(&mut next, &project, call)
            } else {
                let key = project_key(call);
                let id = call.param("repositoryId").expect("repository");
                match next
                    .projects
                    .get_mut(&key)
                    .and_then(|repos| repos.get_mut(id))
                {
                    Some(repo) => self.change(repo, call),
                    None => Err(not_found("RepositoryNotFound")),
                }
            };
            let value = match result {
                Ok(value) => value,
                Err(response) => return response,
            };
            if self
                .store
                .put(KEY, next, Precondition::Matches(current.version))
                .is_ok()
            {
                let status = if call.route == "devops.refs.update" {
                    StatusCode::OK
                } else {
                    StatusCode::CREATED
                };
                return json_response(status, &value);
            }
        }
    }

    fn change(&self, repository: &mut Repository, call: &Call<'_>) -> Result<Value, Response> {
        match call.route {
            "devops.pushes.create" => commits::push(repository, &input(call)?, &self.clock),
            "devops.refs.update" => update_refs(repository, &input::<Vec<RefUpdate>>(call)?),
            _ => Err(unsupported(call.route)),
        }
    }
}

fn create(database: &mut Database, project: &Value, call: &Call<'_>) -> Result<Value, Response> {
    let input: Create = input(call)?;
    if input.name.trim().is_empty()
        || input.name.len() > 128
        || input
            .name
            .chars()
            .any(|ch| ch.is_control() || "/\\?#".contains(ch))
    {
        return Err(commits::invalid(
            "A local repository needs a nonempty name up to 128 bytes without URL separators.",
        ));
    }
    if input
        .project
        .is_some_and(|provided| Some(provided.id.as_str()) != project["id"].as_str())
    {
        return Err(commits::invalid(
            "The repository's project ID must match the request's project.",
        ));
    }
    let repositories = database.projects.entry(project_key(call)).or_default();
    if repositories.values().any(|repo| {
        repo.metadata["name"]
            .as_str()
            .expect("repository name")
            .eq_ignore_ascii_case(&input.name)
    }) {
        return Err(error(
            StatusCode::CONFLICT,
            "RepositoryAlreadyExists",
            "A repository with this name already exists in this project.",
        ));
    }
    let id = database.randomness.next_guid().to_string();
    let project_id = call.param("projectId").expect("project");
    let metadata = json!({
        "id": id, "name": input.name, "project": project,
        "url": format!("{}{project_id}/_apis/git/repositories/{id}", organization_url(call)),
    });
    repositories.insert(
        id,
        Repository {
            metadata: metadata.clone(),
            refs: BTreeMap::new(),
            commits: BTreeMap::new(),
            pushes: BTreeMap::new(),
        },
    );
    Ok(metadata)
}

fn read(repository: &Repository, call: &Call<'_>) -> Result<Value, Response> {
    match call.route {
        "devops.repositories.get" => Ok(repository.metadata.clone()),
        "devops.refs.list" => {
            let filter = decoded_query(call, "filter")?.unwrap_or_default();
            let prefix = format!("refs/{filter}");
            let refs: Vec<_> = repository
                .refs
                .iter()
                .filter(|(name, _id)| filter.is_empty() || name.starts_with(&prefix))
                .map(|(name, id)| json!({ "name": name, "objectId": id }))
                .collect();
            Ok(json!({ "count": refs.len(), "value": refs }))
        }
        "devops.commits.get" => repository
            .commits
            .get(call.param("commitId").expect("commit"))
            .map(|commit| commit.metadata.clone())
            .ok_or_else(|| not_found("CommitNotFound")),
        "devops.pushes.get" => {
            let mut push = repository
                .pushes
                .get(call.param("pushId").expect("push"))
                .cloned()
                .ok_or_else(|| not_found("PushNotFound"))?;
            if let Some(count) = query(call, "includeCommits") {
                let count = count
                    .parse::<usize>()
                    .ok()
                    .filter(|count| *count <= 16)
                    .ok_or_else(|| {
                        unsupported("includeCommits must be an integer from 0 to 16.")
                    })?;
                push["commits"]
                    .as_array_mut()
                    .expect("push commits")
                    .truncate(count);
            }
            match query(call, "includeRefUpdates") {
                Some("false") => {
                    push.as_object_mut().expect("push").remove("refUpdates");
                }
                None | Some("true") => {}
                _ => return Err(unsupported("includeRefUpdates must be a boolean.")),
            }
            Ok(push)
        }
        "devops.items.get" => item(repository, call),
        _ => Err(unsupported(call.route)),
    }
}

fn item(repository: &Repository, call: &Call<'_>) -> Result<Value, Response> {
    let path =
        decoded_query(call, "path")?.ok_or_else(|| commits::invalid("A file path is required."))?;
    let version = decoded_query(call, "versionDescriptor.version")?;
    let kind = query(call, "versionDescriptor.versionType").unwrap_or("branch");
    let id = match kind {
        "0" | "branch" => {
            let name = version
                .as_deref()
                .or_else(|| repository.metadata["defaultBranch"].as_str())
                .ok_or_else(|| not_found("BranchNotFound"))?;
            let name = if name.starts_with("refs/heads/") {
                name.to_owned()
            } else {
                format!("refs/heads/{name}")
            };
            repository
                .refs
                .get(&name)
                .ok_or_else(|| not_found("BranchNotFound"))?
                .clone()
        }
        "2" | "commit" => {
            version.ok_or_else(|| commits::invalid("A commit version is required."))?
        }
        _ => {
            return Err(unsupported(
                "Item versions support only a branch or commit.",
            ));
        }
    };
    let commit = repository
        .commits
        .get(&id)
        .ok_or_else(|| not_found("CommitNotFound"))?;
    let content = commit
        .files
        .get(&path)
        .ok_or_else(|| not_found("ItemNotFound"))?;
    let encoded = percent_encoding::utf8_percent_encode(&path, percent_encoding::NON_ALPHANUMERIC);
    let mut value = json!({
        "path": path, "objectId": commits::hash("blob", content.as_bytes()), "gitObjectType": "blob",
        "commitId": id, "isFolder": false,
        "url": format!("{}/items?path={encoded}", repository.metadata["url"].as_str().expect("repository URL")),
    });
    match query(call, "includeContent") {
        Some("true") => value["content"] = json!(content),
        None | Some("false") => {}
        _ => return Err(unsupported("includeContent must be a boolean.")),
    }
    Ok(value)
}

fn update_refs(repository: &mut Repository, updates: &[RefUpdate]) -> Result<Value, Response> {
    if updates.len() != 1 {
        return Err(unsupported(
            "Local ref updates support one branch per request.",
        ));
    }
    let update = &updates[0];
    let new = update
        .new_object_id
        .as_deref()
        .ok_or_else(|| commits::invalid("A ref update needs newObjectId."))?;
    if !commits::object_id(&update.old_object_id) || !commits::object_id(new) {
        return Err(commits::invalid(
            "Ref object IDs must be 40 lowercase hexadecimal digits.",
        ));
    }
    if new == ZERO {
        return Err(unsupported("Branch deletion is outside this Git scenario."));
    }
    let previous = repository
        .refs
        .get(&update.name)
        .map_or(ZERO, String::as_str);
    let status = if !commits::branch(&update.name) {
        "invalidRefName"
    } else if previous != update.old_object_id {
        "staleOldObjectId"
    } else if !repository.commits.contains_key(new) {
        "unresolvableToCommit"
    } else if previous != ZERO && !ancestor(repository, previous, new) {
        return Err(unsupported(
            "Non-fast-forward branch updates are outside this Git scenario.",
        ));
    } else {
        repository.refs.insert(update.name.clone(), new.to_owned());
        "succeeded"
    };
    Ok(json!({ "count": 1, "value": [{
        "name": update.name, "oldObjectId": update.old_object_id, "newObjectId": new,
        "updateStatus": status, "success": status == "succeeded",
    }] }))
}

fn ancestor(repository: &Repository, old: &str, new: &str) -> bool {
    let mut current = Some(new);
    while let Some(id) = current {
        if id == old {
            return true;
        }
        current = repository
            .commits
            .get(id)
            .and_then(|commit| commit.metadata["parents"][0].as_str());
    }
    false
}

fn find<'a>(database: &'a Database, call: &Call<'_>) -> Result<&'a Repository, Response> {
    database
        .projects
        .get(&project_key(call))
        .and_then(|repos| repos.get(call.param("repositoryId").expect("repository")))
        .ok_or_else(|| not_found("RepositoryNotFound"))
}

fn project_key(call: &Call<'_>) -> String {
    json!([call.param("organization"), call.param("projectId")]).to_string()
}

fn not_found(kind: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        kind,
        "The requested Git object does not exist in this organization, project and repository.",
    )
}

pub(crate) fn actor() -> Value {
    json!({ "id": "00000000-0000-4000-8000-000000000001", "displayName": "Local Author", "uniqueName": "author@example.test" })
}
