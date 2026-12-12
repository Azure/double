//! Microsoft Graph directory reads used by the local acceptance scenarios.

use std::sync::Arc;

use azure_double_directory::{Collection, Directory, Tenant};
use azure_double_provider::http::{self, Method, StatusCode};
use azure_double_provider::{Call, Host, Provider, Request, Response, Route};
use serde_json::{Map, Value, json};

pub struct Graph {
    directory: Arc<Directory>,
}

impl Graph {
    pub fn new(directory: Arc<Directory>) -> Self {
        Self { directory }
    }

    fn response(status: StatusCode, body: Value) -> Response {
        http::Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .body(body.to_string().into())
            .expect("static response headers are valid")
    }

    fn error(status: StatusCode, code: &str, message: &str) -> Response {
        Self::response(
            status,
            json!({"error":{"code":code,"message":message,"innerError":{
                "request-id":"azure-double","date":"1970-01-01T00:00:00Z"
            }}}),
        )
    }

    fn tenant(&self, request: &Request) -> Option<Arc<Tenant>> {
        request
            .headers()
            .get("x-azure-double-tenant")
            .and_then(|v| v.to_str().ok())
            .and_then(|id| self.directory.tenant(id))
            .or_else(|| self.directory.tenants().into_iter().next())
    }

    fn selected(mut value: Map<String, Value>, request: &Request) -> Map<String, Value> {
        let query = request.uri().query().unwrap_or_default();
        let Some(select) = query
            .split('&')
            .find_map(|part| part.strip_prefix("$select="))
        else {
            return value;
        };
        let wanted = select.split(',').map(percent_decode).collect::<Vec<_>>();
        value.retain(|key, _| {
            wanted.iter().any(|name| name == key) || key == "id" || key == "@odata.type"
        });
        value
    }

    fn collection(&self, call: &Call<'_>, collection: Collection) -> Response {
        let Some(tenant) = self.tenant(call.request) else {
            return Self::error(
                StatusCode::NOT_FOUND,
                "TenantNotFound",
                "The tenant was not found.",
            );
        };
        let query = call.request.uri().query().unwrap_or_default();
        let filter = query
            .split('&')
            .find_map(|part| part.strip_prefix("$filter="))
            .map(percent_decode);
        let mut values = tenant
            .resources(collection)
            .filter(|resource| matches_filter(resource.graph(), filter.as_deref()))
            .map(|resource| Value::Object(Self::selected(resource.graph().clone(), call.request)))
            .collect::<Vec<_>>();
        let top = query
            .split('&')
            .find_map(|part| part.strip_prefix("$top="))
            .and_then(|v| v.parse::<usize>().ok());
        let skip = query
            .split('&')
            .find_map(|part| part.strip_prefix("$skiptoken="))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let count = values.len();
        if skip > 0 {
            values = values.into_iter().skip(skip).collect();
        }
        let mut body = Map::from_iter([
            (
                "@odata.context".into(),
                Value::String("$metadata#directoryObjects".into()),
            ),
            ("value".into(), Value::Array(values)),
        ]);
        if query.split('&').any(|part| part == "$count=true") {
            body.insert("@odata.count".into(), count.into());
        }
        if let Some(top) = top.filter(|top| values_len(&body) > *top) {
            body.insert(
                "@odata.nextLink".into(),
                Value::String(format!(
                    "{}?$skiptoken={}",
                    call.origins.get(Host::Graph).unwrap_or("http://localhost/"),
                    skip + top
                )),
            );
            if let Some(Value::Array(items)) = body.get_mut("value") {
                items.truncate(top);
            }
        }
        Self::response(StatusCode::OK, Value::Object(body))
    }

    fn object(&self, call: &Call<'_>, collection: Collection, id: &str) -> Response {
        let Some(tenant) = self.tenant(call.request) else {
            return Self::error(
                StatusCode::NOT_FOUND,
                "TenantNotFound",
                "The tenant was not found.",
            );
        };
        let Some(resource) = tenant.resource(collection, &percent_decode(id)) else {
            return Self::error(
                StatusCode::NOT_FOUND,
                "Request_ResourceNotFound",
                "Resource not found.",
            );
        };
        Self::response(
            StatusCode::OK,
            Value::Object(Self::selected(resource.graph().clone(), call.request)),
        )
    }

    fn membership(&self, call: &Call<'_>, id: &str, transitive: bool) -> Response {
        let Some(tenant) = self.tenant(call.request) else {
            return Self::error(
                StatusCode::NOT_FOUND,
                "TenantNotFound",
                "The tenant was not found.",
            );
        };
        let groups = if transitive {
            tenant.transitive_groups(id).into_iter().collect::<Vec<_>>()
        } else {
            tenant
                .resources(Collection::Groups)
                .filter(|group| {
                    tenant
                        .members(group.id())
                        .iter()
                        .any(|member| member.eq_ignore_ascii_case(id))
                })
                .map(|group| group.id())
                .collect()
        };
        let values: Vec<Value> = groups
            .into_iter()
            .filter_map(|id| tenant.resource(Collection::Groups, id))
            .map(|r| Value::Object(r.graph().clone()))
            .collect();
        Self::response(
            StatusCode::OK,
            json!({"@odata.context":"$metadata#directoryObjects","value":values}),
        )
    }

    fn post_groups(&self, call: &Call<'_>, id: &str, ids_only: bool) -> Response {
        let Some(tenant) = self.tenant(call.request) else {
            return Self::error(
                StatusCode::NOT_FOUND,
                "TenantNotFound",
                "The tenant was not found.",
            );
        };
        let body: Value = serde_json::from_slice(call.request.body()).unwrap_or_default();
        let candidates = body
            .get("groupIds")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let groups = tenant.transitive_groups(id);
        let selected = candidates
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .filter(|candidate| {
                groups
                    .iter()
                    .any(|found| found.eq_ignore_ascii_case(candidate))
            })
            .collect::<Vec<_>>();
        if ids_only {
            Self::response(
                StatusCode::OK,
                json!({"@odata.context":"$metadata#Collection(Edm.String)","value":selected}),
            )
        } else {
            Self::response(
                StatusCode::OK,
                json!({"@odata.context":"$metadata#Collection(Edm.String)","value":selected}),
            )
        }
    }
}

impl Provider for Graph {
    fn routes(&self) -> Vec<Route> {
        vec![
            Route {
                id: "users",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/users",
            },
            Route {
                id: "groups",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/groups",
            },
            Route {
                id: "user",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/users/{id}",
            },
            Route {
                id: "group",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/groups/{id}",
            },
            Route {
                id: "directory-object",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/directoryObjects/{id}",
            },
            Route {
                id: "me",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/me",
            },
            Route {
                id: "user-member-of",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/users/{id}/memberOf",
            },
            Route {
                id: "user-transitive-member-of",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/users/{id}/transitiveMemberOf",
            },
            Route {
                id: "group-member-of",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/groups/{id}/memberOf",
            },
            Route {
                id: "group-transitive-member-of",
                host: Host::Graph,
                method: Method::GET,
                path: "/v1.0/groups/{id}/transitiveMemberOf",
            },
            Route {
                id: "user-check",
                host: Host::Graph,
                method: Method::POST,
                path: "/v1.0/users/{id}/checkMemberGroups",
            },
            Route {
                id: "object-check",
                host: Host::Graph,
                method: Method::POST,
                path: "/v1.0/directoryObjects/{id}/checkMemberGroups",
            },
            Route {
                id: "group-check",
                host: Host::Graph,
                method: Method::POST,
                path: "/v1.0/groups/{id}/checkMemberGroups",
            },
        ]
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        match call.route {
            "users" => self.collection(call, Collection::Users),
            "groups" => self.collection(call, Collection::Groups),
            "user" | "directory-object" => self.object(
                call,
                Collection::Users,
                call.param("id").unwrap_or_default(),
            ),
            "group" => self.object(
                call,
                Collection::Groups,
                call.param("id").unwrap_or_default(),
            ),
            "me" => self
                .tenant(call.request)
                .and_then(|t| {
                    t.user(call.param("id").unwrap_or_default())
                        .map(|r| Self::response(StatusCode::OK, Value::Object(r.graph().clone())))
                })
                .unwrap_or_else(|| {
                    Self::error(
                        StatusCode::BAD_REQUEST,
                        "BadRequest",
                        "The request is not valid.",
                    )
                }),
            "user-member-of" | "group-member-of" => {
                self.membership(call, call.param("id").unwrap_or_default(), false)
            }
            "user-transitive-member-of" | "group-transitive-member-of" => {
                self.membership(call, call.param("id").unwrap_or_default(), true)
            }
            "user-check" | "object-check" | "group-check" => {
                self.post_groups(call, call.param("id").unwrap_or_default(), true)
            }
            _ => Self::error(
                StatusCode::NOT_FOUND,
                "UnknownOperation",
                "The operation is not supported.",
            ),
        }
    }
}

fn percent_decode(value: &str) -> String {
    value
        .replace("%20", " ")
        .replace("%23", "#")
        .replace("%27", "'")
        .replace("%24", "$")
}

fn matches_filter(resource: &Map<String, Value>, filter: Option<&str>) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    filter.split(" or ").any(|term| {
        let mut parts = term.splitn(3, ' ');
        let Some(name) = parts.next() else {
            return false;
        };
        let _operator = parts.next();
        let Some(value) = parts.next() else {
            return false;
        };
        let expected = value.trim_matches('\'').replace("''", "'");
        resource
            .get(name)
            .and_then(Value::as_str)
            .is_some_and(|actual| actual == expected)
    })
}

fn values_len(body: &Map<String, Value>) -> usize {
    body.get("value")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}
