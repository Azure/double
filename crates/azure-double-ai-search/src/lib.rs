//! The `ai-search` provider for Azure Double.
//!
//! The crate declares the `ai-search` service on its own listener. It serves the index and
//! document operations of the Azure AI Search data plane at API version `2026-10-01`, as the
//! `search.json` specification at Azure/azure-rest-api-specs commit
//! `e5e59f73918da507f1295b2d6e7b6667206c7ae6` defines them, for the one search service that the
//! `ai-search service create` management operation creates.
//!
//! A request it can't answer as Azure does, such as one for a vector field or a fuzzy term, gets
//! `501 Not Implemented` with the name of what's missing.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_directory::{DIRECTORY, Directory};
use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{Built, CLOCK, Declaration, Endpoint, Protocol};
use azure_double_provider::resources::decode;
use azure_double_provider::{
    Call, Host, Manage, ManagementError, Operation, Provider, Reply, Response, Route,
};
use azure_double_state::Store;

use routes::SearchRoute;
use wire::Problem;

mod auth;
mod documents;
mod filter;
mod indexes;
mod roles;
mod routes;
mod schema;
mod search;
mod service;
mod text;
mod values;
mod wire;

/// The listener that serves the search service.
pub(crate) const HOST: Host = Host::Named("aiSearch");

/// Declares the `ai-search` service on its listener.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "ai-search",
        "Azure AI Search indexes, documents, and queries.",
        |handles| {
            let directory = handles.require(&DIRECTORY)?;
            let clock = handles.require(&CLOCK)?;
            Ok(Built::new().provider(Box::new(AiSearch {
                directory,
                clock,
                service: service::Service::new(),
                indexes: Store::new(),
            })))
        },
    )
    .endpoints(&[Endpoint {
        host: HOST,
        label: "Azure AI Search",
        listener: "AI Search",
        protocol: Protocol::Http,
        port_option: "--ai-search-port",
        origin_option: "--ai-search-origin",
    }])
    .needs(&CLOCK)
    .needs(&DIRECTORY)
}

/// The Azure AI Search data plane of one search service.
struct AiSearch {
    directory: Arc<Directory>,
    clock: ServiceClock,
    service: service::Service,
    indexes: Store<indexes::Index>,
}

impl AiSearch {
    /// Answers `call`, whose caller the gate let through.
    fn serve(&self, call: &Call<'_>, route: SearchRoute<'_>) -> Result<Response, Problem> {
        let select = wire::select(call, route)?;
        let select = select.as_deref();
        let body = call.request.body();
        match route {
            SearchRoute::CreateIndex => indexes::create(&self.indexes, body),
            SearchRoute::ListIndexes => indexes::list(&self.indexes, select),
            SearchRoute::GetIndex { index } => indexes::get(&self.indexes, &decode(index)),
            SearchRoute::DeleteIndex { index } => indexes::delete(&self.indexes, &decode(index)),
            SearchRoute::IndexDocuments { index } => {
                documents::index(&self.indexes, &decode(index), body)
            }
            SearchRoute::GetDocument { index, key } => {
                documents::get(&self.indexes, &decode(index), &decode(key), select)
            }
            SearchRoute::CountDocuments { index } => {
                documents::count(&self.indexes, &decode(index))
            }
            SearchRoute::Search { index } => {
                let origin = call.origins.get(HOST).unwrap_or_default();
                search::search(&self.indexes, &decode(index), origin, body)
            }
        }
    }
}

impl Provider for AiSearch {
    fn routes(&self) -> Vec<Route> {
        SearchRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(route) = SearchRoute::of(call) else {
            return wire::empty(StatusCode::NOT_FOUND);
        };
        let checks = auth::Checks {
            service: &self.service,
            directory: &self.directory,
            clock: &self.clock,
        };
        if let Some(refused) = checks.authorize(call, route) {
            return refused;
        }
        self.serve(call, route).unwrap_or_else(Problem::response)
    }

    fn management(&self) -> Vec<Operation> {
        service::operations()
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[service::CREATE]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        self.service.manage(call, &self.directory)
    }
}
