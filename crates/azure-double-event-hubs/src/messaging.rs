//! One AMQP 1.0 connection to the Event Hubs listener. The client puts a shared access signature on
//! the `$cbs` node, signed with a key of its namespace's `RootManageSharedAccessKey` rule, and then
//! attaches links: a sender to an event hub or one of its partitions, a receiver to a partition
//! through a consumer group, and a pair of links to the `$management` node that reads an event
//! hub's and a partition's properties.
//!
//! Microsoft documents the token in [Authenticate access to Event Hubs resources using shared
//! access signatures](https://learn.microsoft.com/azure/event-hubs/authenticate-shared-access-signature),
//! and the frames in [AMQP 1.0 in Azure Service Bus and Event Hubs protocol
//! guide](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide).
//! The addresses, the selector filter, the batch format, the annotations of a received event, and
//! the `$management` request and its answer are the ones Azure.Messaging.EventHubs 5.12.2 builds
//! and reads, in `AmqpConnectionScope.cs`, `AmqpFilter.cs`, `AmqpMessageConverter.cs`,
//! `AmqpAnnotatedMessageExtensions.cs`, and `AmqpManagement.cs` at the tag
//! `Azure.Messaging.EventHubs_5.12.2` of Azure/azure-sdk-for-net.

use std::collections::HashMap;
use std::sync::Arc;

use azure_double_amqp::serde_amqp::Value;
use azure_double_amqp::types::definitions::{AmqpError, Error, LinkError};
use azure_double_amqp::types::messaging::annotations::OwnedKey;
use azure_double_amqp::types::messaging::{Accepted, Header, MessageAnnotations, Outcome};
use azure_double_amqp::types::primitives::{OrderedMap, Symbol};
use azure_double_amqp::{
    Delivery, Direction, Handler, Link, Message, Outgoing, PutToken, Response, Status, error,
    missing_entity, rejected, timestamp,
};

use crate::access::Tokens;
use crate::hubs::{EventHub, Hubs, Sent, readers_key};
use crate::log::Event;
use crate::management::{self, MANAGEMENT};
use crate::position::{Cursor, Position};
use crate::readers::{self, Refused};

/// The message format of a transfer that carries several events, each in a data section:
/// `AmqpConstants.AmqpBatchedMessageFormat`, which `AmqpMessageConverter` sets on a batch.
const BATCH_FORMAT: u32 = 0x8001_3700;
/// The filter a receiver names its start with, `AmqpFilter.ConsumerFilterName`.
const SELECTOR: &str = "apache.org:selector-filter:string";
/// The annotation that carries an event's partition key, `AmqpProperty.PartitionKey`.
const PARTITION_KEY: &str = "x-opt-partition-key";
/// The annotations that carry an event's sequence number, offset, and enqueued time.
const SEQUENCE_NUMBER: &str = "x-opt-sequence-number";
const OFFSET: &str = "x-opt-offset";
const ENQUEUED_TIME: &str = "x-opt-enqueued-time";
/// The attach property that carries a receiver's owner level, `AmqpProperty.ConsumerOwnerLevel`.
const OWNER_LEVEL: &str = "com.microsoft:epoch";
/// The capability that a sender asks for to publish idempotently,
/// `AmqpProperty.EnableIdempotentPublishing`.
const IDEMPOTENT: &str = "com.microsoft:idempotent-producer";
/// The most bytes of an event or a batch in the Basic tier, 256 KB in the [Event Hubs
/// quotas](https://learn.microsoft.com/azure/event-hubs/event-hubs-quotas).
const MAX_BASIC_MESSAGE_SIZE: u64 = 262_144;

/// What a link does.
enum Role {
    Send(Sender),
    Receive(Receiver),
    /// Carries requests to the `$management` node, or its responses.
    Management,
}

/// A link that sends events to an event hub, to `partition` or to the partition the event hub
/// picks.
struct Sender {
    event_hub: Arc<EventHub>,
    partition: Option<u32>,
    /// The path of what the link opened, which the connection's tokens must cover.
    path: String,
}

/// A link that receives the events of a partition through a consumer group. Like Azure, a receiver
/// of a consumer group that doesn't exist reads the partition's events, and the group stays absent.
struct Receiver {
    event_hub: Arc<EventHub>,
    partition: u32,
    cursor: Cursor,
    /// The consumer group, and the latest deletion of it before the link attached.
    group: String,
    group_deletion: Option<u64>,
    /// The store key of the partition's receivers, and this one's number among them.
    readers: String,
    reader: u64,
    /// The path of what the link opened, which the connection's tokens must cover.
    path: String,
}

/// What one connection knows: its tokens, and what each link does.
pub(crate) struct Session {
    hubs: Arc<Hubs>,
    tokens: Tokens,
    links: HashMap<(u16, u32), Role>,
    tags: u64,
}

impl Session {
    pub(crate) fn new(hubs: Arc<Hubs>) -> Self {
        Self {
            tokens: Tokens::new(Arc::clone(&hubs)),
            hubs,
            links: HashMap::new(),
            tags: 0,
        }
    }

    /// The event hub `hub`, when the connection's tokens cover `path`, a resource of it.
    fn open(&self, hub: &str, path: &str) -> Result<Arc<EventHub>, Error> {
        let namespace = self.covering(path)?;
        self.hubs
            .event_hub(namespace, hub)
            .ok_or_else(|| missing(&format!("{namespace}/{hub}")))
    }

    /// The namespace of the connection's tokens, when they cover `path` now.
    fn covering(&self, path: &str) -> Result<&str, Error> {
        self.tokens
            .covering(path)
            .map_err(|reason| error(AmqpError::UnauthorizedAccess, &reason))
    }

    /// What `link` does, or the error that refuses it.
    fn role_of(&self, link: &Link) -> Result<Role, Error> {
        let address = link.address.as_deref().unwrap_or_default();
        let path = address.split_once("://").map_or(address, |(_, rest)| {
            rest.split_once('/').map_or("", |(_, path)| path)
        });
        let path = path.trim_matches('/');
        let segments: Vec<&str> = path.split('/').collect();
        if segments == [MANAGEMENT] {
            return Ok(Role::Management);
        }
        let is = |segment: &str, name: &str| segment.eq_ignore_ascii_case(name);
        match (link.direction, segments.as_slice()) {
            (Direction::FromClient, [hub]) if !hub.is_empty() && !hub.starts_with('$') => {
                self.sender(link, path, hub, None)
            }
            (Direction::FromClient, [hub, partitions, id])
                if !hub.starts_with('$') && is(partitions, "Partitions") =>
            {
                self.sender(link, path, hub, Some(id))
            }
            (Direction::ToClient, [hub, groups, group, partitions, id])
                if is(groups, "ConsumerGroups") && is(partitions, "Partitions") =>
            {
                self.receiver(link, path, hub, group, id)
            }
            _ => Err(unserved(&format!("a link to '{address}'"))),
        }
    }

    fn sender(
        &self,
        link: &Link,
        path: &str,
        hub: &str,
        partition: Option<&str>,
    ) -> Result<Role, Error> {
        let event_hub = self.open(hub, path)?;
        let partition = partition
            .map(|id| {
                partition_of(id, event_hub.partitions)
                    .ok_or_else(|| missing(&format!("{}/{path}", event_hub.namespace)))
            })
            .transpose()?;
        if link
            .desired_capabilities
            .iter()
            .any(|name| name == IDEMPOTENT)
        {
            return Err(unserved("idempotent publishing"));
        }
        Ok(Role::Send(Sender {
            event_hub,
            partition,
            path: path.to_owned(),
        }))
    }

    fn receiver(
        &self,
        link: &Link,
        path: &str,
        hub: &str,
        group: &str,
        id: &str,
    ) -> Result<Role, Error> {
        let event_hub = self.open(hub, path)?;
        let namespace = &event_hub.namespace;
        let partition = partition_of(id, event_hub.partitions)
            .ok_or_else(|| missing(&format!("{namespace}/{hub}/Partitions/{id}")))?;
        let position = position_of(link)?;
        let level = owner_level(link)?;
        let cursor = Cursor::new(position, &self.hubs.log(&event_hub, partition));
        let group_deletion = self.hubs.group_deletion(&event_hub, group);
        let readers = readers_key(&event_hub, group, partition);
        let reader = readers::open(&self.hubs.readers, &readers, level)
            .map_err(|refused| not_admitted(&refused, path))?;
        Ok(Role::Receive(Receiver {
            partition,
            cursor,
            group: group.to_owned(),
            group_deletion,
            readers,
            reader,
            path: path.to_owned(),
            event_hub,
        }))
    }

    /// Whether a link that attached can still do what `role` says, or the error that ends it: its
    /// token expired, what it opened was deleted, or another receiver took its place.
    fn keeps(&self, role: &Role) -> Result<(), Error> {
        let (event_hub, path) = match role {
            Role::Send(sender) => (&sender.event_hub, &sender.path),
            Role::Receive(receiver) => (&receiver.event_hub, &receiver.path),
            Role::Management => return Ok(()),
        };
        self.covering(path)?;
        if !self.hubs.exists(event_hub) {
            return Err(missing(&format!(
                "{}/{}",
                event_hub.namespace, event_hub.name
            )));
        }
        let Role::Receive(receiver) = role else {
            return Ok(());
        };
        // Read before the group's deletion, which a delete records before it removes receivers.
        let holds = readers::holds(&self.hubs.readers, &receiver.readers, receiver.reader);
        if self.hubs.group_deletion(event_hub, &receiver.group) != receiver.group_deletion {
            return Err(missing(&format!(
                "{}/{}/ConsumerGroups/{}",
                event_hub.namespace, event_hub.name, receiver.group
            )));
        }
        if holds {
            Ok(())
        } else {
            Err(error(
                LinkError::Stolen,
                &format!(
                    "Another receiver with the same or a higher owner level opened '{path}', which disconnects this one."
                ),
            ))
        }
    }

    /// Stores the events of `message`, one or a batch, in the sender's partition or in the
    /// partition the event hub picks for them.
    fn send(&self, sender: &Sender, message: &Message) -> Outcome {
        let event_hub = &sender.event_hub;
        let envelope_key = partition_key(message);
        let events = match events_of(message, envelope_key.as_deref()) {
            Ok(events) => events,
            Err(refused) => return rejected(refused),
        };
        // The client writes the partition key of a send on the batch and on each of its events. Azure
        // stores a batch whose events have other keys in one partition, and each event keeps its
        // own key. Azure Double refuses it.
        if sender.partition.is_none() && events.iter().any(|(key, _)| *key != envelope_key) {
            return rejected(unserved(
                "a batch with an event whose partition key the batch doesn't have",
            ));
        }
        let target = sender
            .partition
            .unwrap_or_else(|| event_hub.route(envelope_key.as_deref()));
        match self.hubs.append(event_hub, target, events) {
            Some(_) => accepted(),
            None => rejected(missing(&format!(
                "{}/{}",
                event_hub.namespace, event_hub.name
            ))),
        }
    }

    /// Closes what `role`, the role of a link that is gone, holds: a receiver's place on its
    /// partition.
    fn close(&self, role: &Role) {
        if let Role::Receive(receiver) = role {
            readers::close(&self.hubs.readers, &receiver.readers, receiver.reader);
        }
    }

    fn next_tag(&mut self) -> Vec<u8> {
        self.tags += 1;
        self.tags.to_be_bytes().to_vec()
    }
}

impl Handler for Session {
    fn open(&mut self, hostname: Option<&str>) -> Result<(), Error> {
        self.tokens.open(hostname);
        Ok(())
    }

    fn put_token(&mut self, token: PutToken) -> Status {
        self.tokens.put(&token.token_type, &token.token)
    }

    fn attach(&mut self, link: &Link) -> Result<(), Error> {
        let role = self.role_of(link)?;
        self.links.insert((link.channel, link.handle), role);
        Ok(())
    }

    fn max_message_size(&self, link: &Link) -> Option<u64> {
        let Some(Role::Send(sender)) = self.links.get(&(link.channel, link.handle)) else {
            return None;
        };
        let namespace = self.hubs.namespace(&sender.event_hub.namespace)?;
        (namespace.sku == "Basic").then_some(MAX_BASIC_MESSAGE_SIZE)
    }

    fn check(&mut self, link: &Link) -> Result<(), Error> {
        self.links
            .get(&(link.channel, link.handle))
            .map_or(Ok(()), |role| self.keeps(role))
    }

    fn transfer(&mut self, link: &Link, message: Message) -> Outcome {
        match self.links.get(&(link.channel, link.handle)) {
            Some(role @ Role::Send(sender)) => match self.keeps(role) {
                Ok(()) => self.send(sender, &message),
                Err(refused) => rejected(refused),
            },
            _ => rejected(error(
                AmqpError::NotAllowed,
                "The link doesn't take messages from the client.",
            )),
        }
    }

    /// Azure.Messaging.EventHubs 5.12.2 puts a request's fields in its application properties and
    /// sends no body.
    fn takes_requests_without_a_body(&self, _link: &Link) -> bool {
        true
    }

    fn request(&mut self, _link: &Link, request: &Message) -> Result<Response, Error> {
        Ok(management::respond(&self.hubs, &self.tokens, request))
    }

    fn fetch(&mut self, link: &Link, credit: u32) -> Vec<Delivery> {
        let limit = usize::try_from(credit).unwrap_or(usize::MAX);
        let Some(Role::Receive(receiver)) = self.links.get_mut(&(link.channel, link.handle)) else {
            return Vec::new();
        };
        let log = self.hubs.log(&receiver.event_hub, receiver.partition);
        let events = receiver.cursor.read(&log, limit);
        events
            .iter()
            .map(|event| Delivery::new(self.next_tag(), outgoing(event)))
            .collect()
    }

    fn settle(&mut self, _link: &Link, _tag: &[u8], outcome: Outcome) -> Outcome {
        // Reading removes no event, so a receiver's settlement changes nothing.
        outcome
    }

    fn detach(&mut self, link: &Link) {
        if let Some(role) = self.links.remove(&(link.channel, link.handle)) {
            self.close(&role);
        }
    }
}

impl Drop for Session {
    /// Closes the receivers of a connection that ends without detaching them.
    fn drop(&mut self) {
        for (_, role) in std::mem::take(&mut self.links) {
            self.close(&role);
        }
    }
}

/// Where the selector filter of `link` starts it.
fn position_of(link: &Link) -> Result<Position, Error> {
    if let Some(other) = link.filters.iter().find(|name| name.as_str() != SELECTOR) {
        return Err(unserved(&format!("a receiver with the filter {other}")));
    }
    let selector = link
        .filters
        .iter()
        .zip(&link.filter_values)
        .find(|(name, _)| name.as_str() == SELECTOR)
        .and_then(|(_, value)| text(value))
        .ok_or_else(|| {
            unserved("a receiver without a selector filter that names where it starts")
        })?;
    Position::parse(&selector).ok_or_else(|| unserved(&format!("the selector filter '{selector}'")))
}

/// The owner level that `link` asks for, when it names one.
fn owner_level(link: &Link) -> Result<Option<i64>, Error> {
    match link.properties.iter().find(|(name, _)| name == OWNER_LEVEL) {
        None => Ok(None),
        Some((_, Value::Long(level))) => Ok(Some(*level)),
        Some(_) => Err(error(
            AmqpError::InvalidField,
            &format!("The link property {OWNER_LEVEL} isn't a long."),
        )),
    }
}

/// The error for a receiver of `path` that can't open.
fn not_admitted(refused: &Refused, path: &str) -> Error {
    match refused {
        Refused::Owned(level) => error(
            LinkError::Stolen,
            &format!(
                "A receiver with the owner level {level} has '{path}'. Connect with a higher owner level, or close that receiver."
            ),
        ),
        Refused::Full => error(
            AmqpError::ResourceLimitExceeded,
            &format!("'{path}' has 5 receivers without an owner level, the most it can have."),
        ),
    }
}

/// The events that `message` carries, one or a batch. An event of a batch without a partition key
/// gets the one of the batch, `envelope_key`.
fn events_of(message: &Message, envelope_key: Option<&str>) -> Result<Vec<Sent>, Error> {
    refuse_dropped(message)?;
    let envelope_key = envelope_key.map(str::to_owned);
    match message.format {
        0 => return Ok(vec![(envelope_key, message.bare().to_vec())]),
        BATCH_FORMAT => {}
        other => return Err(unserved(&format!("messages in the format {other:#x}"))),
    }
    let mut events = Vec::new();
    for section in message.data() {
        let event = Message::decode(section).map_err(|failure| {
            error(
                AmqpError::DecodeError,
                &format!("An event of the batch doesn't decode: {failure}"),
            )
        })?;
        refuse_dropped(&event)?;
        events.push((
            partition_key(&event).or_else(|| envelope_key.clone()),
            event.bare().to_vec(),
        ));
    }
    if events.is_empty() {
        return Err(error(
            AmqpError::DecodeError,
            "The batch has no data section, so it carries no event.",
        ));
    }
    Ok(events)
}

/// Refuses `message` when it has a part that no receiver would get. The sequence number, the offset,
/// and the enqueued time are accepted, because an application that sends an event it received sends
/// them too, and the new event gets its own.
fn refuse_dropped(message: &Message) -> Result<(), Error> {
    if message.footer {
        return Err(unserved("a message footer"));
    }
    if let Some(header) = &message.header {
        let default = Header::default();
        let set = [
            ("durable", header.durable != default.durable),
            ("priority", header.priority != default.priority),
            ("time to live", header.ttl != default.ttl),
        ];
        if let Some((name, _)) = set.iter().find(|(_, set)| *set) {
            return Err(unserved(&format!("the {name} field of a message header")));
        }
    }
    let annotations = message.annotations.iter().flat_map(|all| all.0.iter());
    for (name, value) in annotations {
        let name = match name {
            OwnedKey::Symbol(name) => name.as_str().to_owned(),
            OwnedKey::Ulong(number) => number.to_string(),
        };
        match (name.as_str(), value) {
            (SEQUENCE_NUMBER | OFFSET | ENQUEUED_TIME, _) | (PARTITION_KEY, Value::String(_)) => {}
            (PARTITION_KEY, _) => {
                return Err(unserved(&format!(
                    "the message annotation {PARTITION_KEY} with a value that isn't a string"
                )));
            }
            _ => return Err(unserved(&format!("the message annotation {name}"))),
        }
    }
    Ok(())
}

/// The message as a receiver gets it: the sender's bare message after the annotations that
/// `AmqpAnnotatedMessageExtensions` reads, with the sequence number as a long, the offset as a
/// string, the enqueued time as a timestamp, and the partition key as a string.
fn outgoing(event: &Event) -> Outgoing {
    let mut annotations = OrderedMap::new();
    let mut annotate = |name: &str, value: Value| {
        annotations.insert(OwnedKey::Symbol(Symbol::from(name)), value);
    };
    annotate(SEQUENCE_NUMBER, Value::Long(event.sequence));
    annotate(OFFSET, Value::String(event.offset.to_string()));
    annotate(ENQUEUED_TIME, Value::Timestamp(timestamp(event.enqueued)));
    if let Some(key) = &event.partition_key {
        annotate(PARTITION_KEY, Value::String(key.clone()));
    }
    Outgoing::new(Header::default(), event.bare.to_vec())
        .with_annotations(MessageAnnotations(annotations))
}

/// The partition key annotation of `message`, when it has one.
fn partition_key(message: &Message) -> Option<String> {
    let annotations = message.annotations.as_ref()?;
    annotations
        .0
        .iter()
        .find_map(|(name, value)| match (name, value) {
            (OwnedKey::Symbol(name), Value::String(key)) if name.as_str() == PARTITION_KEY => {
                Some(key.clone())
            }
            _ => None,
        })
}

/// The partition whose ID is `id`, when the event hub has it.
pub(crate) fn partition_of(id: &str, partitions: u32) -> Option<u32> {
    id.parse::<u32>()
        .ok()
        .filter(|partition| *partition < partitions && id == partition.to_string())
}

/// The text of a filter's value, which is usually a string described by the filter's name.
fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Described(described) => text(&described.value),
        _ => None,
    }
}

/// The error for something that Azure Double doesn't serve.
fn unserved(what: &str) -> Error {
    error(
        AmqpError::NotImplemented,
        &format!("Azure Double doesn't serve {what}."),
    )
}

/// The error for an entity that doesn't exist, with the description that
/// Azure.Messaging.EventHubs 5.12.2 maps to `ResourceNotFound`.
fn missing(entity: &str) -> Error {
    error(AmqpError::NotFound, &missing_entity(entity))
}

fn accepted() -> Outcome {
    Outcome::Accepted(Accepted {})
}

#[cfg(test)]
mod tests;
