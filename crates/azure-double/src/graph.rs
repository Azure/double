//! Microsoft Graph v1.0 reads over one shared tenant snapshot per request.

use std::sync::Arc;

use azure_double_directory::{Collection, Directory, Resource, Tenant};
use azure_double_provider::http::{self, Method, StatusCode};
use azure_double_provider::{Call, Host, Provider, Response, Route};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value, json};

mod auth;
mod membership;
mod query;

pub struct Graph {
    directory: Arc<Directory>,
}

impl Graph {
    pub fn new(directory: Arc<Directory>) -> Result<Self, String> {
        if let Ok(value) = std::env::var("AZURE_DOUBLE_GRAPH_TIME") {
            let seconds = value.parse::<u64>().map_err(|error| {
                format!("Invalid AZURE_DOUBLE_GRAPH_TIME: {error}. Set it to Unix seconds.")
            })?;
            if seconds > 253_402_300_799 {
                return Err("AZURE_DOUBLE_GRAPH_TIME exceeds year 9999. Set it to Unix seconds before that year.".into());
            }
        }
        Ok(Self { directory })
    }

    fn serve(&self, call: &Call<'_>) -> Result<Value, Response> {
        let identity = auth::authenticate(call, &self.directory)?;
        let tenant = &identity.tenant;
        let query =
            query::Query::parse(call.request).map_err(|message| unsupported(call, message))?;
        let id = query::decode(call.param("id").unwrap_or_default())
            .map_err(|message| unsupported(call, message))?;
        match call.route {
            "users" | "groups" => {
                let collection = if call.route == "users" {
                    Collection::Users
                } else {
                    Collection::Groups
                };
                let values = tenant
                    .resources(collection)
                    .filter(|r| query.matches(r.graph()))
                    .map(|r| project(r, collection, &query))
                    .collect();
                collection_page(call, &query, values)
            }
            "me" => {
                if !identity.delegated {
                    return Err(unsupported(
                        call,
                        "Application permissions cannot read /me.",
                    ));
                }
                let user = tenant
                    .user(&identity.oid)
                    .ok_or_else(|| auth::unauthorized(call))?;
                Ok(project(user, Collection::Users, &query))
            }
            "user" | "group" | "object" => {
                let found = match call.route {
                    "user" => tenant
                        .user(&id)
                        .or_else(|| tenant.user_by_principal_name(&id))
                        .map(|r| (r, Collection::Users)),
                    "group" => tenant
                        .resource(Collection::Groups, &id)
                        .map(|r| (r, Collection::Groups)),
                    _ => object(tenant, &id),
                };
                let (resource, kind) = found.ok_or_else(|| {
                    error(
                        call,
                        StatusCode::NOT_FOUND,
                        "Request_ResourceNotFound",
                        "The requested resource was not found.",
                    )
                })?;
                Ok(project(resource, kind, &query))
            }
            route if route.ends_with("-member") || route.ends_with("-transitive") => {
                membership::read(call, tenant, &id, &query)
            }
            route if route.ends_with("-check") || route.ends_with("-get") => {
                membership::action(call, tenant, &id)
            }
            _ => Err(unsupported(call, "This Graph operation is not modeled.")),
        }
    }
}

fn object<'a>(tenant: &'a Tenant, id: &str) -> Option<(&'a Resource, Collection)> {
    tenant.user(id).map(|r| (r, Collection::Users)).or_else(|| {
        tenant
            .resource(Collection::Groups, id)
            .map(|r| (r, Collection::Groups))
    })
}

fn project(resource: &Resource, kind: Collection, query: &query::Query) -> Value {
    let mut value = resource.graph().clone();
    if let Some(fields) = &query.select {
        value.retain(|name, _| fields.contains(name) || name == "id");
    }
    value.insert(
        "@odata.type".into(),
        match kind {
            Collection::Users => "#microsoft.graph.user",
            _ => "#microsoft.graph.group",
        }
        .into(),
    );
    Value::Object(value)
}

fn context(call: &Call<'_>, suffix: &str) -> String {
    format!(
        "{}v1.0/$metadata#{suffix}",
        call.origins
            .get(Host::Graph)
            .expect("Graph listener is running")
    )
}

fn collection_page(
    call: &Call<'_>,
    query: &query::Query,
    values: Vec<Value>,
) -> Result<Value, Response> {
    let count = values.len();
    let start = query.offset;
    let top = query.top.unwrap_or(100);
    if start > count {
        return Err(unsupported(
            call,
            "The continuation is outside this collection.",
        ));
    }
    let more = count - start > top;
    let mut body = Map::from_iter([
        (
            "@odata.context".into(),
            context(call, "directoryObjects").into(),
        ),
        (
            "value".into(),
            Value::Array(values.into_iter().skip(start).take(top).collect()),
        ),
    ]);
    if query.count {
        body.insert("@odata.count".into(), count.into());
    }
    if more {
        let cursor = URL_SAFE_NO_PAD.encode((start + top).to_string());
        let parameters = query.continuation(&cursor);
        body.insert(
            "@odata.nextLink".into(),
            format!(
                "{}{}?{parameters}",
                call.origins
                    .get(Host::Graph)
                    .expect("Graph listener is running")
                    .trim_end_matches('/'),
                call.request.uri().path()
            )
            .into(),
        );
    }
    Ok(Value::Object(body))
}

fn response(status: StatusCode, body: &Value) -> Response {
    http::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(body.to_string().into())
        .expect("static response headers are valid")
}

fn error(call: &Call<'_>, status: StatusCode, code: &str, message: &str) -> Response {
    let client = call
        .request
        .headers()
        .get("client-request-id")
        .and_then(|v| v.to_str().ok());
    let mut bytes = [0_u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .expect("OS randomness supplies request identifiers");
    let mut id = String::new();
    for byte in bytes {
        use std::fmt::Write;
        write!(id, "{byte:02x}").expect("writing to a String cannot fail");
    }
    let date = time::OffsetDateTime::from(auth::instant())
        .format(&time::format_description::well_known::Rfc3339)
        .expect("UTC time is representable");
    let mut result = response(
        status,
        &json!({"error":{"code":code,"message":message,
        "innerError":{"request-id":id,"date":date,"client-request-id":client}}}),
    );
    result.headers_mut().insert(
        "request-id",
        id.parse().expect("hex request ID is a valid header"),
    );
    result
}

fn unsupported(call: &Call<'_>, message: &str) -> Response {
    error(call, StatusCode::NOT_IMPLEMENTED, "NotImplemented", message)
}

impl Provider for Graph {
    fn routes(&self) -> Vec<Route> {
        [
            ("users", Method::GET, "/v1.0/users"),
            ("groups", Method::GET, "/v1.0/groups"),
            ("user", Method::GET, "/v1.0/users/{id}"),
            ("group", Method::GET, "/v1.0/groups/{id}"),
            ("object", Method::GET, "/v1.0/directoryObjects/{id}"),
            ("me", Method::GET, "/v1.0/me"),
            ("user-member", Method::GET, "/v1.0/users/{id}/memberOf"),
            (
                "user-transitive",
                Method::GET,
                "/v1.0/users/{id}/transitiveMemberOf",
            ),
            ("group-member", Method::GET, "/v1.0/groups/{id}/memberOf"),
            (
                "group-transitive",
                Method::GET,
                "/v1.0/groups/{id}/transitiveMemberOf",
            ),
            (
                "user-check",
                Method::POST,
                "/v1.0/users/{id}/checkMemberGroups",
            ),
            (
                "group-check",
                Method::POST,
                "/v1.0/groups/{id}/checkMemberGroups",
            ),
            (
                "object-check",
                Method::POST,
                "/v1.0/directoryObjects/{id}/checkMemberGroups",
            ),
            ("user-get", Method::POST, "/v1.0/users/{id}/getMemberGroups"),
            (
                "group-get",
                Method::POST,
                "/v1.0/groups/{id}/getMemberGroups",
            ),
            (
                "object-get",
                Method::POST,
                "/v1.0/directoryObjects/{id}/getMemberGroups",
            ),
        ]
        .into_iter()
        .map(|(id, method, path)| Route {
            id,
            host: Host::Graph,
            method,
            path,
        })
        .collect()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        match self.serve(call) {
            Ok(value) => response(StatusCode::OK, &value),
            Err(error) => error,
        }
    }
}
