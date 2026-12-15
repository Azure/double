//! An experimental Azure DevOps project metadata lifecycle, exercised by the released Node client.
//!
//! The provider serves only the operations in `docs/azure-devops.md`. It does not establish
//! compatibility with the live service, initialize repositories, or implement authorization.

use azure_double_ambient::Randomness;
use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::{Call, Host, Provider, Response, Route};
use serde_json::json;

mod projects;
mod protocol;

use projects::Projects;
use protocol::{error, json_response, organization_url};

/// The Azure DevOps project provider. All state belongs to this provider instance.
#[derive(Debug)]
pub struct DevOps {
    projects: Projects,
}

impl DevOps {
    /// Starts with no projects and a test-controlled source of identifiers.
    #[must_use]
    pub fn new(randomness: Randomness) -> Self {
        Self {
            projects: Projects::new(randomness),
        }
    }
}

impl Provider for DevOps {
    fn routes(&self) -> Vec<Route> {
        [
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
                "devops.projects.get",
                Method::GET,
                "/{organization}/_apis/projects/{projectId}",
            ),
            (
                "devops.operations.get",
                Method::GET,
                "/{organization}/_apis/operations/{operationId}",
            ),
        ]
        .into_iter()
        .map(|(id, method, path)| Route {
            id,
            method,
            path,
            host: Host::DevOps,
        })
        .collect()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if call
            .request
            .headers()
            .get("authorization")
            .map(HeaderValue::as_bytes)
            != Some(b"Bearer azure-double-local")
        {
            return error(
                StatusCode::UNAUTHORIZED,
                "LocalMarkerRequired",
                "Use the fictional bearer marker 'azure-double-local', never real credentials.",
            );
        }
        match call.route {
            "devops.locations" => return protocol::locations(false),
            "devops.coreLocations" => return protocol::locations(true),
            _ => {}
        }
        if let Err(response) = protocol::check_version(call) {
            return response;
        }
        match call.route {
            "devops.resourceAreas" => json_response(
                StatusCode::OK,
                &json!({
                    "count": 1,
                    "value": [{
                        "id": "79134c72-4a58-4b42-976c-04e7115f32bf",
                        "name": "core",
                        "locationUrl": organization_url(call),
                    }],
                }),
            ),
            "devops.projects.create" => self.projects.create(call),
            "devops.projects.get" => self.projects.get(call),
            "devops.operations.get" => self.projects.operation(call),
            _ => error(
                StatusCode::NOT_IMPLEMENTED,
                "UnsupportedOperation",
                call.route,
            ),
        }
    }
}
