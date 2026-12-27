//! One AMQP 1.0 connection to the Service Bus listener. The client puts a shared access signature
//! on the `$cbs` node, signed with a key of its namespace's `RootManageSharedAccessKey` rule, and
//! then attaches links to queues of that namespace and their dead-letter queues: a sender link to
//! send messages, a receiver link that receives them in peek-lock or receive-and-delete mode and
//! settles them, and links to the queue's `$management` node, which peeks, schedules, cancels,
//! renews locks, and receives and settles deferred messages. A topic takes the same sender links
//! and a `$management` node that schedules and cancels, and each of its subscriptions,
//! `<topic>/Subscriptions/<subscription>`, takes the links of a queue, and rule-manager requests on
//! its `$management` node.
//!
//! Microsoft documents the token in [Service Bus access control with Shared Access
//! Signatures](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-sas), and
//! the frames in [AMQP 1.0 in Azure Service Bus and Event Hubs protocol
//! guide](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide).

use std::collections::HashMap;
use std::sync::Arc;

use azure_double_amqp::serde_amqp::Value;
use azure_double_amqp::types::definitions::{AmqpError, Error, ErrorCondition, Fields};
use azure_double_amqp::types::messaging::{Accepted, Outcome, Rejected};
use azure_double_amqp::types::primitives::Symbol;
use azure_double_amqp::{
    Claims, Delivery, Direction, Handler, Link, Message, PutToken, Response, SigningRule, Status,
    error, missing_entity, rejected,
};

use crate::bus::{Bus, Contents, Entity, Namespace, ROOT_RULE, entity_key, subscription_key};
use crate::management;
use crate::messages::{
    DESCRIPTION, Disposition, Kind, Node, REASON, Taken, changes_of, lock_lost_error,
    optional_text, outgoing, unserved,
};

const DEAD_LETTER: &str = "com.microsoft:dead-letter";
const SESSION_FILTER: &str = "com.microsoft:session-filter";
/// The message format of a batch, whose data sections each hold one encoded message, as the released
/// .NET client sends one (`AmqpMessageConverter.cs` in
/// [Azure.Messaging.ServiceBus](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpMessageConverter.cs#L66-L129)).
const BATCH_FORMAT: u32 = 0x8001_3700;

/// What one connection knows: what its client's tokens cover, and the node of each link.
pub(crate) struct Session {
    bus: Arc<Bus>,
    claims: Claims,
    links: HashMap<(u16, u32), Node>,
}

impl Session {
    pub(crate) fn new(bus: Arc<Bus>) -> Self {
        Self {
            bus,
            claims: Claims::default(),
            links: HashMap::new(),
        }
    }

    /// Adds what a valid `token` covers to what the connection can open. The token is put for
    /// `audience`, the address of the node the client opens next, and Azure refuses a token for a
    /// node whose entity doesn't exist with `404`, naming the audience with the scheme `sb` and
    /// without a port, as the `missing-entities` and `rule-manager` scenarios recorded it.
    fn authorize(&mut self, token_type: &str, token: &str, audience: &str) -> Status {
        let bus = &self.bus;
        let rule = |namespace: &str| {
            let namespace = bus.namespace(namespace)?;
            Some(SigningRule {
                name: ROOT_RULE,
                keys: namespace.keys.clone(),
                created_by: namespace.operation.clone(),
            })
        };
        let missing = |namespace: &str, entity: &str| {
            missing_audience(bus, audience).or_else(|| {
                (!entity.is_empty() && !bus.has_entity(namespace, entity))
                    .then(|| format!("{namespace}/{entity}"))
            })
        };
        self.claims
            .authorize(token_type, token, bus.clock.now(), rule, missing)
            .map_or_else(|refused| refused, |()| Status::new(202, "Accepted"))
    }

    /// The node `link` addresses, or the error that refuses the link. A link to the queue's
    /// `$management` node addresses the queue, or its dead-letter queue for
    /// `<queue>/$deadletterqueue/$management`. The namespace is read once, so that the one whose
    /// keys made the signatures is the one whose entity the link opens.
    fn node_of(&self, link: &Link) -> Result<Node, Error> {
        let unauthorized = |reason: &str| error(AmqpError::UnauthorizedAccess, reason);
        let namespace = self.claims.namespace().map_err(unauthorized)?;
        let found = self.bus.namespace(namespace);
        if let Some(found) = &found {
            self.claims
                .check_namespace(&found.operation)
                .map_err(unauthorized)?;
        }
        let address = link.address.as_deref().unwrap_or_default();
        let path = address.split_once("://").map_or(address, |(_, rest)| {
            rest.split_once('/').map_or("", |(_, path)| path)
        });
        let path = path.trim_matches('/');
        let mut segments: Vec<&str> = path.split('/').collect();
        let management = segments
            .last()
            .is_some_and(|last| last.eq_ignore_ascii_case("$management"));
        if management {
            segments.pop();
        }
        let dead = segments.len() >= 2
            && segments
                .last()
                .is_some_and(|last| last.eq_ignore_ascii_case("$deadletterqueue"));
        if dead {
            segments.pop();
        }
        // A token for an entity, or for the topic of a subscription, covers the entity's nodes.
        // The released JavaScript client signs the address of the node itself, and such a token
        // covers that node only.
        let covered = self.claims.paths().any(|(signed, _)| {
            signed.is_empty()
                || path.eq_ignore_ascii_case(signed)
                || (1..=segments.len())
                    .any(|count| segments[..count].join("/").eq_ignore_ascii_case(signed))
        });
        let unserved = || {
            error(
                AmqpError::NotImplemented,
                &format!(
                    "Azure Double serves links to queues, topics, subscriptions and their dead-letter queues only, not to '{address}'."
                ),
            )
        };
        let (entity, subscription) = match segments.as_slice() {
            [entity] => (*entity, None),
            [topic, subscriptions, subscription]
                if subscriptions.eq_ignore_ascii_case("Subscriptions") =>
            {
                (*topic, Some(*subscription))
            }
            _ => return Err(unserved()),
        };
        if entity.is_empty() || entity.starts_with('$') || subscription.is_some_and(str::is_empty) {
            return Err(unserved());
        }
        let sends = link.direction == Direction::FromClient && !management;
        if dead && sends {
            return Err(error(
                AmqpError::NotImplemented,
                "Azure Double doesn't serve sending to a dead-letter queue.",
            ));
        }
        if !covered {
            return Err(unauthorized(&format!(
                "No shared access signature on $cbs covers '{namespace}/{entity}'."
            )));
        }
        let Some(found) = found else {
            let label = format!("{namespace}/{entity}");
            return Err(error(AmqpError::NotFound, &missing_entity(&label)));
        };
        let node = self.entity_node(
            link,
            (namespace, &found, entity, subscription),
            dead,
            sends,
            management,
        )?;
        if link.filters.iter().any(|filter| filter == SESSION_FILTER) {
            return Err(error(
                AmqpError::NotAllowed,
                "A sessionful message receiver cannot be created on an entity that does not require sessions.",
            ));
        }
        if !link.filters.is_empty() {
            return Err(error(
                AmqpError::NotImplemented,
                &format!(
                    "Azure Double serves receivers without filters only, not with {}.",
                    link.filters.join(", ")
                ),
            ));
        }
        Ok(node)
    }

    /// The node of the entity, or of its dead-letter queue when `dead`, that `link` attaches to.
    /// The entity is a queue or a topic of a namespace, or a topic's subscription. The namespace
    /// comes with its name in lowercase, which Azure's messages show. `sends` says that the link
    /// sends to the entity itself, not to its `$management` node.
    fn entity_node(
        &self,
        link: &Link,
        (namespace, found, entity, subscription): (&str, &Namespace, &str, Option<&str>),
        dead: bool,
        sends: bool,
        management: bool,
    ) -> Result<Node, Error> {
        let not_found = |label: &str| error(AmqpError::NotFound, &missing_entity(label));
        let key = entity_key(found, entity);
        let entry = self.bus.entity(&key);
        let receives = link.direction == Direction::ToClient && !management;
        let settings = |contents: &Contents| receives.then(|| Arc::clone(&contents.queue));
        Ok(
            match (subscription, entry.as_ref().map(|entry| &*entry.value)) {
                (None, Some(Entity::Queue(contents))) => Node {
                    queue: key,
                    identity: Arc::clone(&contents.identity),
                    settings: settings(contents),
                    _receiver: None,
                    dead,
                    kind: Kind::Queue,
                    label: format!("{namespace}:Queue:{}", contents.queue.name),
                },
                (None, Some(Entity::Topic(contents))) => {
                    let label = format!("{namespace}:Topic:{}", contents.topic.name);
                    // A receiver of a topic itself finds no entity, which Azure names with the link's
                    // name, as the `missing-entities` scenario recorded it.
                    if (!sends && !management) || dead {
                        return Err(not_found(&format!("{label}|{}", link.name)));
                    }
                    Node {
                        queue: key,
                        identity: Arc::clone(&contents.identity),
                        settings: None,
                        _receiver: None,
                        dead: false,
                        kind: Kind::Topic,
                        label,
                    }
                }
                (Some(subscription), Some(Entity::Queue(contents))) => {
                    return Err(not_found(&format!(
                        "{namespace}:Queue:{}|{subscription}",
                        contents.queue.name
                    )));
                }
                (Some(subscription), Some(Entity::Topic(contents))) => {
                    let label = format!("{namespace}:Topic:{}|{subscription}", contents.topic.name);
                    let name = subscription.to_ascii_lowercase();
                    let Some(attached) = contents.subscriptions.get(&name) else {
                        return Err(not_found(&label));
                    };
                    if sends {
                        return Err(error(
                            AmqpError::NotAllowed,
                            "Invalid operation. Cannot create a message sender for a subscription.",
                        ));
                    }
                    Node {
                        queue: subscription_key(found, entity, subscription),
                        identity: Arc::clone(&attached.identity),
                        settings: settings(attached),
                        _receiver: None,
                        dead,
                        kind: Kind::Subscription,
                        label,
                    }
                }
                (_, None) => return Err(not_found(&format!("{namespace}/{entity}"))),
            },
        )
    }
}

/// `audience`, a node's address such as `amqps://<namespace>.<host>/<topic>/$management`, with the
/// scheme `sb` and without a port, when its namespace has no entity named by its first segment.
/// An audience without a scheme doesn't say where its host ends, so it names nothing missing.
fn missing_audience(bus: &Bus, audience: &str) -> Option<String> {
    let (_, rest) = audience.split_once("://")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.split(':').next().unwrap_or(authority);
    let namespace = host.split('.').next().unwrap_or(host).to_ascii_lowercase();
    let path = path.trim_matches('/');
    let entity = path.split('/').next().unwrap_or_default();
    (!entity.is_empty() && !entity.starts_with('$') && !bus.has_entity(&namespace, entity))
        .then(|| format!("sb://{host}/{path}"))
}

impl Handler for Session {
    fn open(&mut self, hostname: Option<&str>) -> Result<(), Error> {
        self.claims.open(hostname);
        Ok(())
    }

    fn put_token(&mut self, token: PutToken) -> Status {
        self.authorize(&token.token_type, &token.token, &token.audience)
    }

    fn attach(&mut self, link: &Link) -> Result<(), Error> {
        let mut node = self.node_of(link)?;
        if node.kind == Kind::Subscription && node.settings.is_some() {
            self.bus.receive_from(&mut node)?;
        }
        self.links.insert((link.channel, link.handle), node);
        Ok(())
    }

    fn check(&mut self, link: &Link) -> Result<(), Error> {
        let node = self.links.get(&(link.channel, link.handle));
        node.and_then(|node| self.bus.ended(node))
            .map_or(Ok(()), Err)
    }

    fn transfer(&mut self, link: &Link, message: Message) -> Outcome {
        let Some(node) = self.links.get(&(link.channel, link.handle)) else {
            return rejected(error(AmqpError::NotFound, "The link has no queue."));
        };
        let messages = match separate(message) {
            Ok(messages) => messages,
            Err(refused) => return rejected(refused),
        };
        let stored = if node.kind == Kind::Topic {
            self.bus.publish(node, &messages)
        } else {
            self.bus.enqueue(node, &messages)
        };
        match stored {
            Some(_) => Outcome::Accepted(Accepted {}),
            None => rejected(error(AmqpError::NotFound, &missing_entity(&node.label))),
        }
    }

    fn request(&mut self, link: &Link, request: &Message) -> Result<Response, Error> {
        let Some(node) = self.links.get(&(link.channel, link.handle)) else {
            return Err(error(AmqpError::NotFound, "The link has no queue."));
        };
        Ok(management::answer(&self.bus, node, request))
    }

    fn fetch(&mut self, link: &Link, credit: u32) -> Vec<Delivery> {
        let Some(node) = self.links.get(&(link.channel, link.handle)) else {
            return Vec::new();
        };
        let limit = usize::try_from(credit).unwrap_or(usize::MAX);
        // A delivery the receiver settles on send carries no lock token: the released .NET client
        // reads a lock token only from a 16-byte delivery tag (`AmqpMessageConverter.cs` in
        // [Azure.Messaging.ServiceBus](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpMessageConverter.cs#L155-L159)),
        // so the tag is the 8-byte sequence number instead.
        let delivery = |(message, lock): &Taken| match lock {
            Some(lock) => Delivery::new(lock.token.to_vec(), outgoing(message, Some(lock.until))),
            None => Delivery::new(
                message.sequence.to_be_bytes().to_vec(),
                outgoing(message, None),
            ),
        };
        let taken = self.bus.receive(node, limit, link.settled_on_send);
        taken.iter().map(delivery).collect()
    }

    fn settle(&mut self, link: &Link, tag: &[u8], outcome: Outcome) -> Outcome {
        let Some(node) = self.links.get(&(link.channel, link.handle)) else {
            return rejected(lock_lost_error());
        };
        let settled = disposition_of(&outcome)
            .and_then(|disposition| self.bus.dispose(node, &[tag], &disposition));
        match (settled, outcome) {
            // The outcome comes back without the error that named the dead-letter reason: a client
            // takes `rejected` with an error as a refusal (`check_disposition_outcome` in
            // [receiver.py](https://github.com/Azure/azure-sdk-for-python/blob/azure-servicebus_7.15.0/sdk/servicebus/azure-servicebus/azure/servicebus/_pyamqp/receiver.py#L26-L66)).
            (Ok(()), Outcome::Rejected(_)) => Outcome::Rejected(Rejected { error: None }),
            (Ok(()), other) => other,
            (Err(refused), _) => rejected(refused),
        }
    }

    fn detach(&mut self, link: &Link) {
        self.links.remove(&(link.channel, link.handle));
    }
}

/// The messages that a transfer carries, each of which a queue here can store: `message` itself, or
/// the ones in a batch's data sections.
fn separate(message: Message) -> Result<Vec<Message>, Error> {
    let messages = if message.format == BATCH_FORMAT {
        message
            .data()
            .iter()
            .map(|data| Message::decode(data))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|problem| error(AmqpError::DecodeError, &problem.to_string()))?
    } else {
        vec![message]
    };
    if messages.is_empty() {
        return Err(error(AmqpError::DecodeError, "The batch has no messages."));
    }
    match messages.iter().find_map(unserved) {
        Some(feature) => Err(error(
            AmqpError::NotImplemented,
            &format!("Azure Double doesn't serve {feature}."),
        )),
        None => Ok(messages),
    }
}

/// How `outcome` settles a delivery, or the error that refuses it.
fn disposition_of(outcome: &Outcome) -> Result<Disposition, Error> {
    let invalid = |problem: String| error(AmqpError::InvalidField, &problem);
    match outcome {
        Outcome::Accepted(_) => Ok(Disposition::Complete),
        // The released .NET client abandons with `modified` (`GetAbandonOutcome` in
        // [AmqpReceiver.cs](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpReceiver.cs#L1081-L1082)).
        // Its AMQP library releases a delivery that arrives while no receive waits on a link
        // without prefetch (`OnReceiveMessage` in
        // [ReceivingAmqpLink.cs](https://github.com/Azure/azure-amqp/blob/v2.7.0/Microsoft.Azure.Amqp/Amqp/ReceivingAmqpLink.cs#L566-L620)),
        // so the message returns to the queue without a counted delivery.
        Outcome::Released(_) => Ok(Disposition::Release),
        Outcome::Modified(modified) => {
            let changes = modified.message_annotations.as_ref().map(fields);
            let changes = changes_of(changes.unwrap_or_default()).map_err(invalid)?;
            Ok(if modified.undeliverable_here == Some(true) {
                Disposition::Defer(changes)
            } else {
                Disposition::Abandon(changes)
            })
        }
        Outcome::Rejected(Rejected {
            error: Some(refusal),
        }) if refusal.condition == ErrorCondition::Custom(Symbol::from(DEAD_LETTER)) => {
            let mut properties = refusal.info.as_deref().map(fields).unwrap_or_default();
            let mut take = |name: &str| {
                let index = properties.iter().position(|(key, _)| key == name);
                let value = index.map(|index| properties.remove(index).1);
                optional_text(name, value.as_ref()).map_err(invalid)
            };
            let (reason, description) = (take(REASON)?, take(DESCRIPTION)?);
            Ok(Disposition::DeadLetter {
                reason,
                description,
                changes: changes_of(properties).map_err(invalid)?,
            })
        }
        // The released .NET client dead-letters with a bare `rejected` outcome when it
        // gives no reason, description or property (`GetRejectedOutcome` in
        // [AmqpReceiver.cs](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpReceiver.cs#L965-L1000)).
        Outcome::Rejected(Rejected { error: None }) => Ok(Disposition::DeadLetter {
            reason: None,
            description: None,
            changes: Vec::new(),
        }),
        Outcome::Rejected(_) => Err(error(
            AmqpError::NotImplemented,
            "Azure Double settles a received message by completing, abandoning, deferring or dead-lettering it.",
        )),
    }
}

/// The application properties that `fields` names, as a settlement carries them.
fn fields(fields: &Fields) -> Vec<(String, Value)> {
    fields
        .iter()
        .map(|(name, value)| (name.as_str().to_owned(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
