//! The released client's discovery and API-version negotiation.

use azure_double_provider::http::StatusCode;
use azure_double_provider::http::header::{ACCEPT, CONTENT_TYPE, HeaderValue};
use azure_double_provider::{Bytes, Call, Host, Response};
use serde_json::{Value, json};

pub(crate) fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

pub(crate) fn error(status: StatusCode, code: &str, message: &str) -> Response {
    json_response(status, &json!({ "message": message, "typeKey": code }))
}

pub(crate) fn unsupported(message: &str) -> Response {
    error(
        StatusCode::NOT_IMPLEMENTED,
        "AzureDoubleUnsupported",
        message,
    )
}

pub(crate) fn organization_url(call: &Call<'_>) -> String {
    format!(
        "{}{}/",
        call.origins
            .get(Host::DevOps)
            .expect("the DevOps listener is running"),
        call.param("organization")
            .expect("the route captures the organization")
    )
}

pub(crate) fn origin(call: &Call<'_>, host: Host) -> String {
    let uri: azure_double_provider::http::Uri = call
        .origins
        .get(host)
        .expect("the listener is running")
        .parse()
        .expect("origins are validated URLs");
    format!(
        "{}://{}",
        uri.scheme_str().expect("an origin has a scheme"),
        uri.authority().expect("an origin has an authority")
    )
}

pub(crate) fn query<'a>(call: &'a Call<'_>, name: &str) -> Option<&'a str> {
    call.request.uri().query()?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then_some(value)
    })
}

pub(crate) fn check_version(call: &Call<'_>) -> Result<(), Response> {
    let allowed: &[&str] = match call.route {
        "devops.projects.get" => &["api-version", "includeCapabilities", "includeHistory"],
        "devops.operations.get" => &["api-version", "pluginId"],
        _ => &["api-version"],
    };
    let mut seen = Vec::new();
    for pair in call
        .request
        .uri()
        .query()
        .into_iter()
        .flat_map(|query| query.split('&'))
    {
        let Some((name, _)) = pair.split_once('=') else {
            return Err(unsupported("Query parameters must include a value."));
        };
        if !allowed.contains(&name) || seen.contains(&name) {
            return Err(unsupported(
                "Unknown or repeated query parameters are outside this experimental scenario.",
            ));
        }
        seen.push(name);
    }
    let header_version = call
        .request
        .headers()
        .get(ACCEPT)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| {
            header
                .split(';')
                .find_map(|part| part.trim().strip_prefix("api-version="))
        });
    let query_version = query(call, "api-version");
    if query_version.or(header_version) != Some("7.1")
        || header_version.is_some_and(|version| version != "7.1")
    {
        return Err(unsupported(
            "This experimental provider accepts only api-version 7.1.",
        ));
    }
    Ok(())
}

pub(crate) fn locations(core: bool) -> Response {
    let (id, area, resource, template, resource_version) = if core {
        (
            "603fe2ac-9723-48b9-88ad-09305aa6c6e1",
            "core",
            "projects",
            "_apis/{resource}/{projectId}",
            4,
        )
    } else {
        (
            "e81700f7-3be2-46de-8624-2eb35882fcaa",
            "Location",
            "resourceAreas",
            "_apis/{resource}",
            1,
        )
    };
    json_response(
        StatusCode::OK,
        &json!({
            "count": 1,
            "value": [{
                "id": id, "area": area, "resourceName": resource, "routeTemplate": template,
                "resourceVersion": resource_version, "minVersion": "7.1",
                "maxVersion": "7.1", "releasedVersion": "7.1",
            }],
        }),
    )
}

pub(crate) fn git_locations() -> Response {
    let resources = [
        (
            "9946fd70-0d40-406e-b686-b4744cbbcc37",
            "pullRequests",
            "{project}/_apis/git/repositories/{repositoryId}/{resource}/{pullRequestId}",
            2,
        ),
        (
            "4b6702c7-aa35-4b89-9c96-b9abf6d3e540",
            "reviewers",
            "{project}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/{resource}/{reviewerId}",
            1,
        ),
        (
            "ab6e2e5d-a0b7-4153-b64a-a4efe0d49449",
            "threads",
            "{project}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}/{resource}/{threadId}",
            1,
        ),
    ];
    let values: Vec<_> = resources.into_iter().map(|(id, name, template, version)| json!({
        "id": id, "area": "git", "resourceName": name, "routeTemplate": template,
        "resourceVersion": version, "minVersion": "7.1", "maxVersion": "7.1", "releasedVersion": "7.1",
    })).collect();
    json_response(
        StatusCode::OK,
        &json!({ "count": values.len(), "value": values }),
    )
}
