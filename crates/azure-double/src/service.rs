//! The registry's management operation: `azure-double service show` and the
//! `/api/management/service` route report which services run, why each started, and whether each
//! optional integration is present.
//!
//! Every instance reports its registry, so this operation is built in like the service clock's.

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::Roster;
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::Map;

const SHOW: &str = "service-show";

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

/// Reports the registry's roster.
#[derive(Debug)]
pub(crate) struct Services {
    roster: Roster,
}

impl Services {
    pub(crate) fn new(roster: Roster) -> Self {
        Self { roster }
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
        vec![Operation {
            id: SHOW,
            summary: "Show the services that run and why, whether each optional integration is present, and the services that don't run.",
            noun: "service",
            verb: "show",
            method: Method::GET,
            path: "/service",
            input: &[],
            output: Output::Item(REPORT),
        }]
    }

    fn manage(&self, _call: &Manage<'_>) -> Result<Reply, ManagementError> {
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
