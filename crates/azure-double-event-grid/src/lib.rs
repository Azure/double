//! The `event-grid` provider for Azure Double: custom topics, and the pull delivery of namespace
//! topics.
//!
//! A test creates a topic or a namespace through Resource Manager at `2025-02-15`, as
//! `Azure.ResourceManager.EventGrid` does. A custom topic's keys come from `listKeys`, and its
//! endpoint is on the Event Grid listener, which accepts events signed with a key, with a shared
//! access signature, or with a Microsoft Entra ID token. An accepted event isn't pushed anywhere;
//! a management operation lists it. A namespace topic copies each event to the queue of each of its
//! event subscriptions, from which a client receives and settles it under a lock.

use azure_double_directory::DIRECTORY;
use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{Built, CLOCK, Declaration, Endpoint, Protocol};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{
    ADMISSION, Access, Call, Host, Manage, ManagementError, Operation, Provider, Reply, Response,
    Route, response,
};

use routes::{DataRoute, ResourceRoute, TopicRoute};

mod accepted;
mod arm;
mod input;
mod namespace;
mod queue;
mod routes;
mod signature;
mod topic;
mod wire;

/// The listener that serves the events of every topic and namespace.
pub(crate) const HOST: Host = Host::Named("eventGrid");

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = "event-grid";

/// The service's one-line summary.
const SUMMARY: &str = "Azure Event Grid: custom topics, and namespace topics with pull delivery.";

/// The service `event-grid`, which serves its resources on the Resource Manager listener and its
/// events on a listener of its own.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, SUMMARY, |handles| {
        let clock = handles.require(&CLOCK)?;
        let directory = handles.require(&DIRECTORY)?;
        let arm = arm::Arm::new(handles.require(&RESOURCES)?);
        Ok(Built::new().provider(Box::new(EventGrid {
            arm,
            clock,
            directory,
        })))
    })
    .hosts(&[Host::ResourceManager])
    .endpoints(&[Endpoint {
        host: HOST,
        label: "Azure Event Grid",
        listener: "Event Grid",
        protocol: Protocol::Http,
        port_option: "--event-grid-port",
        origin_option: "--event-grid-origin",
    }])
    .management(&[accepted::ROOT])
    .needs(&CLOCK)
    .needs(&DIRECTORY)
    .needs(&RESOURCES)
    .needs(&ADMISSION)
}

/// The provider: the topics, namespaces and event subscriptions, and what checks a caller.
struct EventGrid {
    arm: arm::Arm,
    clock: azure_double_ambient::ServiceClock,
    directory: std::sync::Arc<azure_double_directory::Directory>,
}

impl Provider for EventGrid {
    fn routes(&self) -> Vec<Route> {
        let mut routes = ResourceRoute::routes();
        routes.extend(TopicRoute::routes());
        routes.extend(DataRoute::routes());
        routes
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        Some(Access {
            action: ResourceRoute::of(call)?.action(),
            api_versions: &[arm::API_VERSION],
            unsupported_version: |_| {
                response::error(
                    StatusCode::BAD_REQUEST,
                    "UnsupportedApiVersion",
                    &format!(
                        "Azure Double requires api-version={} exactly once for Microsoft.EventGrid.",
                        arm::API_VERSION
                    ),
                )
            },
        })
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if let Some(route) = ResourceRoute::of(call) {
            return self.arm.handle(call, route);
        }
        if TopicRoute::of(call).is_some() {
            return topic::publish(call, &self.arm, &self.directory, &self.clock);
        }
        let route = DataRoute::of(call).expect("one of the routes");
        namespace::handle(call, route, &self.arm, &self.directory, &self.clock)
    }

    fn management(&self) -> Vec<Operation> {
        accepted::operations()
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        accepted::UNVERSIONED
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        accepted::manage(call, &self.arm)
    }
}
