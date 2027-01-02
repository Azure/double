//! The registry's management operations. `azure-double service show` and the
//! `/api/management/service` route report which services run, why each started, and whether each
//! optional integration is present. `azure-double service list` and `/api/management/services`
//! list every declared service by category, as the portal's All services page shows them.
//!
//! Every instance reports its registry, so these operations are built in like the service clock's.

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::Roster;
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::{Map, Value, json};

const SHOW: &str = "service-show";
const LIST: &str = "service-list";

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

/// Reports the registry's roster and lists every declared service.
#[derive(Debug)]
pub(crate) struct Services {
    roster: Roster,
}

impl Services {
    pub(crate) fn new(roster: Roster) -> Self {
        Self { roster }
    }

    fn list(&self) -> Vec<Record> {
        self.roster
            .listings()
            .iter()
            .map(|listing| {
                record(json!({
                    "name": listing.name,
                    "title": listing.title,
                    "category": listing.category.name(),
                    "summary": listing.summary,
                    "running": listing.running,
                    "start": listing.start(),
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
                summary: "List every service by category, whether it runs, and the option that starts it when it doesn't.",
                noun: "service",
                verb: "list",
                method: Method::GET,
                path: "/services",
                input: &[],
                output: Output::List(LISTING),
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == LIST {
            return Ok(Reply::List(self.list()));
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
