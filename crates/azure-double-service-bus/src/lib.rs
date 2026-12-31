//! The `service-bus` provider for Azure Double.
//!
//! Resource Manager creates Service Bus namespaces, their queues, topics, subscriptions and rules,
//! and lists the keys of each namespace's `RootManageSharedAccessKey` rule. The Service Bus
//! listener speaks AMQP 1.0, through [`azure_double_amqp`], to clients that sign in with a shared
//! access signature made with one of those keys: they send messages to a queue or a topic, now or
//! for a scheduled time, and receive and settle them from a queue or a subscription in peek-lock
//! mode or remove them as they receive them. A subscription's rules select the copies it gets.

use std::sync::Arc;
use std::time::Duration;

use azure_double_amqp::Settings;
use azure_double_provider::registry::{Built, CLOCK, Declaration, Endpoint, Protocol, RANDOMNESS};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::stream::{Connection, Serving, StreamHandler};
use azure_double_provider::{Access, Call, Host, Provider, Response, Route};

mod bus;
mod management;
mod messages;
mod messaging;
mod namespaces;
mod rules;
mod sql;
mod topics;

use bus::Bus;
use namespaces::NamespaceRoute;
use topics::TopicRoute;

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = "service-bus";

/// The service's one-line summary.
const SUMMARY: &str = "Serves Azure Service Bus queues, topics, subscriptions and rules over AMQP 1.0 for namespaces created through Resource Manager.";

/// The listener that speaks AMQP 1.0.
const LISTENER: Host = Host::Named("serviceBus");

/// The largest message a link accepts from a client: 256 KB, the maximum message size of the
/// Standard tier in the Service Bus quotas
/// (<https://learn.microsoft.com/azure/service-bus-messaging/service-bus-quotas>).
/// Azure.Messaging.ServiceBus 7.21.0 takes its send limit from the max-message-size of the link's
/// attach, and refuses every send when the attach leaves it out.
const MAX_MESSAGE_SIZE: u64 = 262_144;

/// How often a connection looks again for messages to give a receiver that has credit, so a
/// message whose lock expired goes out again.
const RECHECK: Duration = Duration::from_millis(100);

/// The service `service-bus`.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, SUMMARY, |handles| {
        let clock = handles.require(&CLOCK)?;
        let bus = Bus::new(
            clock,
            handles.require(&RESOURCES)?,
            handles.require(&RANDOMNESS)?.stream(NAME).seed(),
        );
        Ok(Built::new().provider(Box::new(ServiceBus { bus })))
    })
    .hosts(&[Host::ResourceManager])
    .endpoints(&[Endpoint {
        host: LISTENER,
        label: "Azure Service Bus",
        listener: "Service Bus",
        protocol: Protocol::Stream { scheme: "amqp" },
        port_option: "--service-bus-port",
        origin_option: "--service-bus-origin",
    }])
    .needs(&CLOCK)
    .needs(&RESOURCES)
    .needs(&RANDOMNESS)
}

struct ServiceBus {
    bus: Arc<Bus>,
}

impl Provider for ServiceBus {
    fn routes(&self) -> Vec<Route> {
        let mut routes = NamespaceRoute::routes();
        routes.extend(TopicRoute::routes());
        routes
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        let action = NamespaceRoute::of(call)
            .map(namespaces::action)
            .or_else(|| TopicRoute::of(call).map(topics::action))?;
        Some(namespaces::access(action))
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        namespaces::handle(&self.bus, call)
    }

    fn stream_handler(&self, host: Host) -> Option<Arc<dyn StreamHandler>> {
        (host == LISTENER).then(|| {
            Arc::new(Listener {
                bus: Arc::clone(&self.bus),
            }) as Arc<dyn StreamHandler>
        })
    }
}

/// Speaks AMQP 1.0 on each connection to the Service Bus listener.
struct Listener {
    bus: Arc<Bus>,
}

impl StreamHandler for Listener {
    fn serve(&self, connection: Connection) -> Serving {
        let handler = messaging::Session::new(Arc::clone(&self.bus));
        // Azure.Messaging.ServiceBus 7.21.0 opens its connection with MSSBCBS and no credentials,
        // and azure-servicebus 7.15.0 for Python opens it with ANONYMOUS. Both then put a shared
        // access signature on the $cbs node.
        let settings = Settings::new(NAME, &["MSSBCBS", "ANONYMOUS"])
            .with_max_message_size(MAX_MESSAGE_SIZE)
            .with_recheck(RECHECK);
        let stream = connection.stream;
        Box::pin(async move { azure_double_amqp::serve(stream, handler, settings).await })
    }
}
