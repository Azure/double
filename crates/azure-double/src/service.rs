//! The registry's management operations. `azure-double service show` and the
//! `/api/management/service` route report which services run, why each started, and whether each
//! optional integration is present. `azure-double service list` and `/api/management/services`
//! list every declared service by category, as the portal's All services page shows them, with
//! the resource types each running service serves and how many of each the instance holds.
//! `azure-double resource list` and `/api/management/resources` list those resources.
//! `azure-double resource search` and `/api/management/search` find the services, resource types and
//! resources whose name or ID holds a query, as the portal's search box shows them.
//!
//! Every instance reports its registry, so these operations are built in like the service clock's.

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::{ResourceTypes, Roster};
use azure_double_provider::resources::{self, Resources};
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::{Map, Value, json};

const SHOW: &str = "service-show";
const LIST: &str = "service-list";
const RESOURCES: &str = "resource-list";
const SEARCH: &str = "resource-search";

/// The longest query `resource search` takes, in characters.
const QUERY_MAX: usize = 100;
/// The most matches of each kind `resource search` returns, and how many it returns by default.
const LIMIT_MAX: usize = 50;
const LIMIT_DEFAULT: usize = 5;

const LISTING: &[Field] = &[
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The service's name, the word `--service` takes.",
    },
    Field {
        name: "title",
        kind: Kind::Text,
        required: true,
        summary: "The name a person knows the service by, such as Azure Key Vault.",
    },
    Field {
        name: "category",
        kind: Kind::Text,
        required: true,
        summary: "The group the service is listed under, following the Azure product categories, such as Security.",
    },
    Field {
        name: "summary",
        kind: Kind::Text,
        required: true,
        summary: "What the service does, in one sentence.",
    },
    Field {
        name: "running",
        kind: Kind::Boolean,
        required: true,
        summary: "Whether the service runs in this instance.",
    },
    Field {
        name: "start",
        kind: Kind::Text,
        required: false,
        summary: "The option that starts the service, or null when it runs.",
    },
    Field {
        name: "resourceTypes",
        kind: Kind::List,
        required: true,
        summary: "Each Resource Manager type the running service serves in resource groups, with the number of resources of that type the instance holds.",
    },
];

const TYPE: Field = Field {
    name: "type",
    kind: Kind::Text,
    required: false,
    summary: "Only resources of this Resource Manager type, such as Microsoft.KeyVault/vaults, compared without regard to case.",
};

const RESOURCE: &[Field] = &[
    Field {
        name: "id",
        kind: Kind::Text,
        required: true,
        summary: "The resource's Resource Manager ID.",
    },
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The resource's name.",
    },
    Field {
        name: "type",
        kind: Kind::Text,
        required: true,
        summary: "The resource's type, such as Microsoft.KeyVault/vaults.",
    },
    Field {
        name: "location",
        kind: Kind::Text,
        required: true,
        summary: "The region the resource was created in.",
    },
    Field {
        name: "subscriptionId",
        kind: Kind::Text,
        required: true,
        summary: "The subscription that holds the resource.",
    },
    Field {
        name: "resourceGroup",
        kind: Kind::Text,
        required: true,
        summary: "The resource group that holds the resource.",
    },
];

const QUERY: Field = Field {
    name: "query",
    kind: Kind::Text,
    required: true,
    summary: "The text to find, 1 to 100 characters, compared without regard to case with each service's, resource type's and resource's name and ID.",
};

const LIMIT: Field = Field {
    name: "limit",
    kind: Kind::Integer,
    required: false,
    summary: "The most matches of each kind to return, 1 to 50. Leave it out for 5.",
};

const MATCH: &[Field] = &[
    Field {
        name: "kind",
        kind: Kind::Text,
        required: true,
        summary: "What matched: service, resourceType or resource.",
    },
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The name a person knows it by: the service's title, the type, or the resource's name.",
    },
    Field {
        name: "id",
        kind: Kind::Text,
        required: true,
        summary: "The service's name, the type, or the resource's Resource Manager ID.",
    },
    Field {
        name: "detail",
        kind: Kind::Text,
        required: true,
        summary: "The service's category, the title of the service that serves the type, or the resource's type.",
    },
    Field {
        name: "total",
        kind: Kind::Integer,
        required: true,
        summary: "How many matches of this kind there are, including those past the limit.",
    },
];

const RUNNING: Field = Field {
    name: "running",
    kind: Kind::List,
    required: true,
    summary: "The services that run, in the order they were built, each with why it started (core, asked for, or needed by a service that was asked for) and the listeners it serves in hosts.",
};

const INTEGRATIONS: Field = Field {
    name: "integrations",
    kind: Kind::List,
    required: true,
    summary: "Each optional integration of a running service, and whether the service that offers it is present.",
};

const NOT_STARTED: Field = Field {
    name: "notStarted",
    kind: Kind::List,
    required: true,
    summary: "The services that are declared and don't run, each with the option that starts it.",
};

const REPORT: &[Field] = &[RUNNING, INTEGRATIONS, NOT_STARTED];

/// Reports the registry's roster and lists the resources the instance holds.
pub(crate) struct Services {
    roster: Roster,
    resource_types: ResourceTypes,
    resources: Resources,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services")
            .field("roster", &self.roster)
            .finish_non_exhaustive()
    }
}

impl Services {
    pub(crate) fn new(roster: Roster, resource_types: ResourceTypes, resources: Resources) -> Self {
        Self {
            roster,
            resource_types,
            resources,
        }
    }

    fn list(&self) -> Vec<Record> {
        self.roster
            .listings()
            .iter()
            .map(|listing| {
                let types: Vec<Value> = if listing.running {
                    self.resource_types
                        .in_groups(listing.name)
                        .into_iter()
                        .map(|kind| json!({"type": kind, "count": self.resources.list(Some(kind)).len()}))
                        .collect()
                } else {
                    Vec::new()
                };
                record(json!({
                    "name": listing.name,
                    "title": listing.title,
                    "category": listing.category.name(),
                    "summary": listing.summary,
                    "running": listing.running,
                    "start": listing.start(),
                    "resourceTypes": types,
                }))
            })
            .collect()
    }

    /// The services, resource types and resources whose name or ID holds `query`, without regard
    /// to case, in that order and in the order `service list` and `resource list` give them, at
    /// most `limit` of each kind. Only what those listings show can match.
    fn search(
        &self,
        query: Option<&str>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, ManagementError> {
        let query = query.unwrap_or_default().trim();
        if query.is_empty() {
            return Err(ManagementError::invalid_input(format!(
                "The query is empty. Send 1 to {QUERY_MAX} characters to search for."
            )));
        }
        let length = query.chars().count();
        if length > QUERY_MAX {
            return Err(ManagementError::invalid_input(format!(
                "The query is {length} characters long. Send 1 to {QUERY_MAX} characters to search for."
            )));
        }
        let limit = limit.map_or(Ok(LIMIT_DEFAULT), |sent| {
            usize::try_from(sent)
                .ok()
                .filter(|limit| (1..=LIMIT_MAX).contains(limit))
                .ok_or_else(|| {
                    ManagementError::invalid_input(format!(
                        "The limit {sent} is out of range. Send 1 to {LIMIT_MAX}, or leave out limit for {LIMIT_DEFAULT} matches of each kind."
                    ))
                })
        })?;
        let query = query.to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&query);
        let listings = self.list();
        let services: Vec<[&str; 3]> = listings
            .iter()
            .map(|listing| {
                let field = |name| listing.fields[name].as_str().unwrap_or_default();
                [field("title"), field("name"), field("category")]
            })
            .collect();
        let types: Vec<[&str; 3]> = listings
            .iter()
            .flat_map(|listing| {
                let title = listing.fields["title"].as_str().unwrap_or_default();
                listing.fields["resourceTypes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(move |kind| {
                        let kind = kind["type"].as_str().unwrap_or_default();
                        [kind, kind, title]
                    })
            })
            .collect();
        let resources = self.resources(None)?;
        let resources: Vec<[&str; 3]> = resources
            .iter()
            .map(|resource| {
                let field = |name| resource.fields[name].as_str().unwrap_or_default();
                [field("name"), field("id"), field("type")]
            })
            .collect();
        let mut found = Vec::new();
        for (kind, candidates) in [
            ("service", services),
            ("resourceType", types),
            ("resource", resources),
        ] {
            let matches: Vec<[&str; 3]> = candidates
                .into_iter()
                .filter(|[name, id, _]| holds(name) || holds(id))
                .collect();
            let total = matches.len();
            found.extend(matches.into_iter().take(limit).map(|[name, id, detail]| {
                record(
                    json!({"kind": kind, "name": name, "id": id, "detail": detail, "total": total}),
                )
            }));
        }
        Ok(found)
    }

    /// The resources of type `kind`, or of every type, or the not-started error when `kind` is a
    /// type that only a service that isn't running serves.
    fn resources(&self, kind: Option<&str>) -> Result<Vec<Record>, ManagementError> {
        if let Some(service) = kind.and_then(|kind| self.roster.not_started_serving(kind)) {
            return Err(ManagementError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "ServiceNotStarted",
                service.message(),
            ));
        }
        Ok(self
            .resources
            .list(kind)
            .into_iter()
            .map(|resource| {
                let id = resource["id"].as_str().unwrap_or_default();
                let (subscription, group) = resources::group_of(id).unwrap_or_default();
                record(json!({
                    "id": id,
                    "name": resource["name"],
                    "type": resource["type"],
                    "location": resource["location"],
                    "subscriptionId": subscription,
                    "resourceGroup": group,
                }))
            })
            .collect())
    }
}

fn record(fields: Value) -> Record {
    Record {
        fields: match fields {
            Value::Object(fields) => fields,
            _ => Map::new(),
        },
        version: None,
    }
}

impl Provider for Services {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// The report declares no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        vec![
            Operation {
                id: SHOW,
                summary: "Show the services that run and why, whether each optional integration is present, and the services that don't run.",
                noun: "service",
                verb: "show",
                method: Method::GET,
                path: "/service",
                input: &[],
                output: Output::Item(REPORT),
            },
            Operation {
                id: LIST,
                summary: "List every service by category, whether it runs, and how many resources of each type it serves the instance holds.",
                noun: "service",
                verb: "list",
                method: Method::GET,
                path: "/services",
                input: &[],
                output: Output::List(LISTING),
            },
            Operation {
                id: RESOURCES,
                summary: "List the resources the instance holds in its resource groups, across subscriptions, of one type or all.",
                noun: "resource",
                verb: "list",
                method: Method::GET,
                path: "/resources",
                input: &[TYPE],
                output: Output::List(RESOURCE),
            },
            Operation {
                id: SEARCH,
                summary: "Find the services, resource types and resources whose name or ID holds the query, grouped by kind, at most limit of each.",
                noun: "resource",
                verb: "search",
                method: Method::GET,
                path: "/search",
                input: &[QUERY, LIMIT],
                output: Output::List(MATCH),
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        match call.operation {
            LIST => return Ok(Reply::List(self.list())),
            RESOURCES => return self.resources(call.text(TYPE.name)).map(Reply::List),
            SEARCH => {
                return self
                    .search(call.text(QUERY.name), call.integer(LIMIT.name))
                    .map(Reply::List);
            }
            _ => {}
        }
        let report = self.roster.report();
        let mut fields = Map::new();
        for field in REPORT {
            fields.insert(field.name.to_owned(), report[field.name].clone());
        }
        Ok(Reply::Item(Record {
            fields,
            version: None,
        }))
    }
}
