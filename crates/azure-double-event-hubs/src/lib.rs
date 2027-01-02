//! The `event-hubs` provider for Azure Double.
//!
//! Resource Manager creates Event Hubs namespaces, their event hubs and consumer groups, and lists
//! the keys of each namespace's `RootManageSharedAccessKey` rule. The Event Hubs listener speaks
//! AMQP 1.0, through [`azure_double_amqp`], to clients that sign in with a shared access signature
//! made with one of those keys: they send events to an event hub or a partition, read a partition
//! through a consumer group from a position, and read an event hub's and a partition's properties.

use std::sync::Arc;
use std::time::Duration;

use azure_double_amqp::Settings;
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration, Endpoint, Protocol};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::stream::{Connection, Serving, StreamHandler};
use azure_double_provider::{Access, Call, Host, Provider, Response, Route};

mod access;
mod hubs;
mod log;
mod management;
mod messaging;
mod namespaces;
mod position;
mod readers;
mod retention;

use hubs::Hubs;
use namespaces::NamespaceRoute;

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = "event-hubs";

/// The service's one-line summary.
const SUMMARY: &str =
    "Serves Azure Event Hubs over AMQP 1.0 for namespaces created through Resource Manager.";

/// The listener that speaks AMQP 1.0.
const LISTENER: Host = Host::Named("eventHubs");

/// The largest message a link accepts from a client: 1 MB, the maximum size of an event of the
/// Standard tier in the
/// [Event Hubs quotas](https://learn.microsoft.com/azure/event-hubs/event-hubs-quotas).
/// Azure.Messaging.EventHubs 5.12.2 takes the largest batch it builds from the max-message-size of
/// the sender link's attach.
const MAX_MESSAGE_SIZE: u64 = 1_048_576;

/// How often a connection looks again for events to give a receiver that has credit, so an event
/// that another connection sends reaches it.
const RECHECK: Duration = Duration::from_millis(100);

/// The service `event-hubs`.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, SUMMARY, |handles| {
        let clock = handles.require(&CLOCK)?;
        let hubs = Hubs::new(clock, handles.require(&RESOURCES)?);
        Ok(Built::new().provider(Box::new(EventHubs { hubs })))
    })
    .listed("Azure Event Hubs", Category::Analytics)
    .hosts(&[Host::ResourceManager])
    .resource_types(&["Microsoft.EventHub/namespaces"])
    .endpoints(&[Endpoint {
        host: LISTENER,
        label: "Azure Event Hubs",
        listener: "Event Hubs",
        protocol: Protocol::Stream { scheme: "amqp" },
        port_option: "--event-hubs-port",
        origin_option: "--event-hubs-origin",
    }])
    .needs(&CLOCK)
    .needs(&RESOURCES)
}

struct EventHubs {
    hubs: Arc<Hubs>,
}

impl Provider for EventHubs {
    fn routes(&self) -> Vec<Route> {
        NamespaceRoute::routes()
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        NamespaceRoute::of(call).map(namespaces::access)
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(route) = NamespaceRoute::of(call) else {
            return azure_double_provider::namespaces::not_implemented("Unknown Event Hubs route.");
        };
        namespaces::handle(&self.hubs, call, route)
    }

    fn stream_handler(&self, host: Host) -> Option<Arc<dyn StreamHandler>> {
        (host == LISTENER).then(|| {
            Arc::new(Listener {
                hubs: Arc::clone(&self.hubs),
            }) as Arc<dyn StreamHandler>
        })
    }
}

/// Speaks AMQP 1.0 on each connection to the Event Hubs listener.
struct Listener {
    hubs: Arc<Hubs>,
}

impl StreamHandler for Listener {
    fn serve(&self, connection: Connection) -> Serving {
        let handler = messaging::Session::new(Arc::clone(&self.hubs));
        // Azure.Messaging.EventHubs 5.12.2 opens its connection with MSSBCBS and no credentials,
        // and azure-eventhub 5.15.1 for Python opens it with ANONYMOUS. Both then put a shared
        // access signature on the $cbs node.
        let settings = Settings::new(NAME, &["MSSBCBS", "ANONYMOUS"])
            .with_max_message_size(MAX_MESSAGE_SIZE)
            .with_recheck(RECHECK);
        let stream = connection.stream;
        Box::pin(async move { azure_double_amqp::serve(stream, handler, settings).await })
    }
}
