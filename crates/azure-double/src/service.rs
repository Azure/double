//! The registry's management operations. `azure-double service show` and the
//! `/api/management/service` route report which services run, why each started, and whether each
//! optional integration is present. `azure-double service list` and `/api/management/services`
//! list every declared service by category, as the portal's All services page shows them, with
//! the resource types each running service serves and how many of each the instance holds.
//! `azure-double resource list` and `/api/management/resources` list those resources.
//!
//! Every instance reports its registry, so these operations are built in like the service clock's.

use std::collections::BTreeSet;

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::{ResourceTypes, Roster, Scope, Target};
use azure_double_provider::resources::{self, Resources};
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::{Map, Value, json};

const SHOW: &str = "service-show";
const LIST: &str = "service-list";
const RESOURCES: &str = "resource-list";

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

    /// The types `service` serves in resource groups, in the order it declares them.
    fn types_of(&self, service: &str) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        self.resource_types
            .served()
            .filter(|served| {
                served.service == service
                    && served.target == Target::Resource
                    && served.scope == Scope::ResourceGroup
            })
            .map(|served| served.resource_type.as_str())
            .filter(|kind| seen.insert(kind.to_ascii_lowercase()))
            .collect()
    }

    fn list(&self) -> Vec<Record> {
        self.roster
            .listings()
            .iter()
            .map(|listing| {
                let types: Vec<Value> = if listing.running {
                    self.types_of(listing.name)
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

    fn resources(&self, kind: Option<&str>) -> Vec<Record> {
        self.resources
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
            .collect()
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
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        match call.operation {
            LIST => return Ok(Reply::List(self.list())),
            RESOURCES => return Ok(Reply::List(self.resources(call.text(TYPE.name)))),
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
