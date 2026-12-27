//! What happens to the messages of a queue: they are stored, wait for a scheduled time, expire,
//! and are locked and settled. Each request reads the queue once and writes every change in one
//! compare-and-swap, so of two connections that act on the same message, one wins and the other
//! sees the result.
//!
//! Microsoft documents the settlements, dead-lettering, deferral, scheduling, expiry and duplicate
//! detection in [Message transfers, locks, and
//! settlement](https://learn.microsoft.com/azure/service-bus-messaging/message-transfers-locks-settlement),
//! [Overview of Service Bus dead-letter
//! queues](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-dead-letter-queues),
//! [Message deferral](https://learn.microsoft.com/azure/service-bus-messaging/message-deferral),
//! [Scheduled messages](https://learn.microsoft.com/azure/service-bus-messaging/message-sequencing#scheduled-messages),
//! [Message expiration](https://learn.microsoft.com/azure/service-bus-messaging/message-expiration),
//! and [Duplicate detection](https://learn.microsoft.com/azure/service-bus-messaging/duplicate-detection).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_amqp::serde_amqp::Value;
use azure_double_amqp::types::definitions::{AmqpError, Error, ErrorCondition, LinkError};
use azure_double_amqp::types::messaging::annotations::OwnedKey;
use azure_double_amqp::types::messaging::{
    ApplicationProperties, Header, MessageAnnotations, MessageId,
};
use azure_double_amqp::types::primitives::{OrderedMap, SimpleValue, Symbol, Timestamp};
use azure_double_amqp::{Message, Outgoing, error, missing_entity, timestamp};

use crate::bus::{
    Bus, Contents, Entity, Lock, Queue, State, Stored, TopicContents, subscription_of,
};
use crate::rules::{self, Delivery};

pub(crate) const LOCK_LOST: &str = "com.microsoft:message-lock-lost";
pub(crate) const SCHEDULED_ANNOTATION: &str = "x-opt-scheduled-enqueue-time";
/// The application properties that carry why a message was dead-lettered.
pub(crate) const REASON: &str = "DeadLetterReason";
pub(crate) const DESCRIPTION: &str = "DeadLetterErrorDescription";
/// Why a link that receives messages ends when an update changes its queue. An update of a subscription
/// that would do so is refused.
const SETTINGS_CHANGED: &str =
    "The settings of the queue or subscription that the link receives from changed.";
/// How many sequence numbers a queue gives, at least, between two removals of the message IDs that
/// its duplicate detection no longer needs.
const PRUNE_EVERY: i64 = 256;

/// What kind of entity a node belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Queue,
    Topic,
    Subscription,
}

/// The node a link addresses: a queue or a subscription, by its store key, or its dead-letter
/// queue, or a topic.
#[derive(Clone)]
pub(crate) struct Node {
    pub(crate) queue: String,
    /// The identity of the entity that the link was attached to. A later entity of the same name
    /// has another one, so the link doesn't reach it.
    pub(crate) identity: Arc<()>,
    /// The settings the queue had when a link that receives its messages was attached. The link
    /// ends when an update changes them. Any other link has none, and stays.
    pub(crate) settings: Option<Arc<Queue>>,
    /// Counts the link among the open receivers of a subscription, when it's one, once
    /// [`Bus::receive_from`] attached it.
    pub(crate) _receiver: Option<Arc<()>>,
    pub(crate) dead: bool,
    pub(crate) kind: Kind,
    /// The entity as Azure names it in an error, such as `orders:Topic:events|audit` for a
    /// subscription.
    pub(crate) label: String,
}

impl Node {
    /// Whether `contents` is the queue that the link was attached to.
    fn is_of(&self, contents: &Contents) -> bool {
        Arc::ptr_eq(&contents.identity, &self.identity)
    }

    /// Whether an update changed the settings of the queue since the link was attached to receive
    /// its messages.
    fn is_outdated(&self, contents: &Contents) -> bool {
        let settings = self.settings.as_ref();
        settings.is_some_and(|settings| !Arc::ptr_eq(settings, &contents.queue))
    }
}

/// The application properties a settlement sets on a message.
pub(crate) type Changes = Vec<(String, SimpleValue)>;

/// How a client settles a locked message, with the application properties it changes.
#[derive(Clone)]
pub(crate) enum Disposition {
    Complete,
    Abandon(Changes),
    Release,
    Defer(Changes),
    DeadLetter {
        reason: Option<String>,
        description: Option<String>,
        changes: Changes,
    },
}

/// A request names a sequence number that no message it can take has.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NoMessage;

/// Why a cancel removes nothing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NotCanceled {
    /// A number names no message that a client scheduled, or two numbers name the same one.
    Missing,
    /// An earlier cancel that named this number was refused.
    Refused(i64),
}

/// A message that a receiver takes, and the lock it holds on the message unless the message left
/// the queue.
pub(crate) type Taken = (Arc<Stored>, Option<Lock>);

/// What the service time does to a message.
enum Passed {
    Nothing,
    Changed(Stored),
    Dropped,
}

/// Refuses a cancel of `sequences` when one is in `refused`.
fn check_refused(refused: &BTreeSet<i64>, sequences: &[i64]) -> Result<(), NotCanceled> {
    let named = sequences.iter().find(|sequence| refused.contains(sequence));
    named.map_or(Ok(()), |sequence| Err(NotCanceled::Refused(*sequence)))
}

fn has_repeats(sequences: &[i64]) -> bool {
    let mut seen = BTreeSet::new();
    !sequences.iter().all(|sequence| seen.insert(sequence))
}

impl Bus {
    /// The error that ends a link to `node`: its entity is gone, also when another one was created
    /// with the same name, or an update changed the settings that the link receives under.
    pub(crate) fn ended(&self, node: &Node) -> Option<Error> {
        let (key, subscription) = subscription_of(&node.queue)
            .map_or((node.queue.as_str(), None), |(topic, name)| {
                (topic, Some(name))
            });
        let entry = self.entity(key);
        let contents = match (entry.as_ref().map(|entry| &*entry.value), subscription) {
            (Some(Entity::Topic(topic)), None) if Arc::ptr_eq(&topic.identity, &node.identity) => {
                return None;
            }
            (Some(Entity::Queue(contents)), None) => Some(contents),
            (Some(Entity::Topic(topic)), Some(name)) => topic.subscriptions.get(name),
            _ => None,
        };
        match contents.filter(|contents| node.is_of(contents)) {
            None => Some(error(AmqpError::NotFound, &missing_entity(&node.label))),
            Some(contents) if node.is_outdated(contents) => {
                Some(error(LinkError::DetachForced, SETTINGS_CHANGED))
            }
            Some(_) => None,
        }
    }

    /// Counts `node` among the open receivers of its subscription, and gives it the settings that the
    /// subscription has then. This writes the store entry, so an update of the subscription comes
    /// entirely before it or finds the receiver.
    pub(crate) fn receive_from(&self, node: &mut Node) -> Result<(), Error> {
        let attached = self.change_node(node, |contents, _| {
            contents.attached = Arc::new(());
            (Arc::clone(&contents.queue), contents.receivers.token())
        });
        let Some((settings, receiver)) = attached else {
            return Err(error(AmqpError::NotFound, &missing_entity(&node.label)));
        };
        *node = Node {
            settings: Some(settings),
            _receiver: Some(receiver),
            ..node.clone()
        };
        Ok(())
    }

    /// Applies `change` to the queue or subscription of `node` as [`Bus::change`] does, or returns
    /// `None` when it no longer exists.
    pub(crate) fn change_node<T>(
        &self,
        node: &Node,
        mut change: impl FnMut(&mut Contents, SystemTime) -> T,
    ) -> Option<T> {
        let changed = self.change(&node.queue, |contents, now| {
            node.is_of(contents).then(|| change(contents, now))
        });
        changed.flatten()
    }

    /// Applies `change` to the topic of `node` as [`Bus::change_topic`] does, or returns `None`
    /// when it no longer exists.
    fn change_topic_node<T>(
        &self,
        node: &Node,
        mut change: impl FnMut(&mut TopicContents, SystemTime, &mut dyn FnMut() -> [u8; 16]) -> T,
    ) -> Option<T> {
        let changed = self.change_topic(&node.queue, |contents, now, newid| {
            Arc::ptr_eq(&contents.identity, &node.identity).then(|| change(contents, now, newid))
        });
        changed.flatten()
    }

    /// Gives `messages` to the topic of `node`, and returns the sequence number the topic gave each,
    /// or `None` for one that it dropped as a duplicate. Each subscription gets the copies its
    /// rules select. The result is `None` when the topic doesn't exist.
    pub(crate) fn publish(&self, node: &Node, messages: &[Message]) -> Option<Vec<Option<i64>>> {
        self.change_topic_node(node, |contents, now, newid| {
            messages
                .iter()
                .map(|message| contents.take(message, now, newid))
                .collect()
        })
    }

    /// Removes the scheduled messages of the topic of `node` with the numbers `sequences`, or none
    /// as [`TopicContents::cancel`] describes. The result is `None` when the topic doesn't exist.
    pub(crate) fn cancel_topic(
        &self,
        node: &Node,
        sequences: &[i64],
    ) -> Option<Result<(), NotCanceled>> {
        self.change_topic_node(node, |contents, _, _| contents.cancel(sequences))
    }

    /// Stores `messages` in the queue of `node` and returns the sequence number of each, or `None` for
    /// one that the queue dropped as a duplicate. The result is `None` when the queue doesn't
    /// exist.
    pub(crate) fn enqueue(&self, node: &Node, messages: &[Message]) -> Option<Vec<Option<i64>>> {
        self.change_node(node, |contents, now| {
            contents.activate(now);
            messages
                .iter()
                .map(|message| contents.push(message, now))
                .collect()
        })
    }

    /// Gives a receiver of `node` at most `limit` messages, locked for it, or removed from the
    /// queue when `settled`. A receiver whose link an update of the queue ends gets none.
    pub(crate) fn receive(&self, node: &Node, limit: usize, settled: bool) -> Vec<Taken> {
        let taken = self.change_node(node, |contents, now| {
            if node.is_outdated(contents) {
                return Vec::new();
            }
            contents.sweep(now, true);
            let receivable = |message: &Stored| {
                message.dead == node.dead
                    && !message.pending
                    && message.state != State::Deferred
                    && message.lock.is_none()
            };
            let messages: Vec<_> = contents
                .messages
                .values()
                .filter(|message| receivable(message))
                .take(limit)
                .cloned()
                .collect();
            self.take(contents, messages, now, settled)
        });
        taken.unwrap_or_default()
    }

    /// Locks each of `messages` for a receiver, or removes it from the queue when `settled`.
    fn take(
        &self,
        contents: &mut Contents,
        messages: Vec<Arc<Stored>>,
        now: SystemTime,
        settled: bool,
    ) -> Vec<Taken> {
        let until = now + contents.queue.lock_duration;
        messages
            .into_iter()
            .map(|message| {
                if settled {
                    contents.remove(message.sequence);
                    return (message, None);
                }
                let token = self.next_lock_token();
                let lock = Lock { token, until };
                contents.set(Stored {
                    lock: Some(lock.clone()),
                    ..Stored::clone(&message)
                });
                (message, Some(lock))
            })
            .collect()
    }

    /// At most `count` messages of `node` from the sequence number `from`. Azure still shows an
    /// expired message of a queue to a peek, until a receiver would get it. The result is `None`
    /// when the queue doesn't exist.
    pub(crate) fn peek(&self, node: &Node, from: i64, count: usize) -> Option<Vec<Arc<Stored>>> {
        self.change_node(node, |contents, now| {
            contents.sweep(now, node.dead);
            contents
                .messages
                .range(from..)
                .map(|(_, message)| message)
                .filter(|message| message.dead == node.dead)
                .take(count)
                .cloned()
                .collect()
        })
    }

    /// Takes the deferred messages of `node` with the numbers `sequences`, or none when a number
    /// names no deferred message or a receiver holds its lock. A deferred message expires only
    /// here, when a client asks for it, and it expires even when the request takes none. The
    /// result is `None` when the queue doesn't exist.
    pub(crate) fn receive_deferred(
        &self,
        node: &Node,
        sequences: &[i64],
        settled: bool,
    ) -> Option<Result<Vec<Taken>, NoMessage>> {
        self.change_node(node, |contents, now| {
            contents.sweep(now, false);
            let deferred = |contents: &Contents, sequence: &i64| {
                let message = contents.messages.get(sequence)?;
                (message.dead == node.dead
                    && message.state == State::Deferred
                    && message.lock.is_none())
                .then(|| Arc::clone(message))
            };
            for sequence in sequences {
                let message = deferred(contents, sequence);
                if let Some(message) =
                    message.filter(|message| !message.dead && has_expired(message, now))
                {
                    contents.expire(&message);
                }
            }
            let messages = sequences
                .iter()
                .map(|sequence| deferred(contents, sequence).ok_or(NoMessage))
                .collect::<Result<_, _>>()?;
            Ok(self.take(contents, messages, now, settled))
        })
    }

    /// Removes the messages of `node` that a client scheduled with the numbers `sequences`, or
    /// none when a number names no such message, or the same one as another. A message whose
    /// scheduled time has come stays in the queue. As in Azure, canceling a canceled message again
    /// succeeds until its scheduled time, and a number of a refused cancel can't be canceled later.
    /// The result is `None` when the queue doesn't exist.
    pub(crate) fn cancel(&self, node: &Node, sequences: &[i64]) -> Option<Result<(), NotCanceled>> {
        self.change_node(node, |contents, now| {
            if node.dead {
                return Err(NotCanceled::Missing);
            }
            contents.activate(now);
            check_refused(&contents.refused, sequences)?;
            if contents.canceled.values().any(|due| *due <= now) {
                Arc::make_mut(&mut contents.canceled).retain(|_, due| *due > now);
            }
            let enqueued: BTreeSet<i64> = contents
                .messages
                .values()
                .filter(|message| !message.dead)
                .filter_map(|message| message.was)
                .collect();
            let mut waiting = Vec::new();
            let mut missing = has_repeats(sequences);
            for sequence in sequences {
                let message = contents.messages.get(sequence);
                let due = message.and_then(|message| message.scheduled.filter(|_| message.pending));
                if let Some(due) = due {
                    waiting.push((*sequence, due));
                } else {
                    missing |=
                        !contents.canceled.contains_key(sequence) && !enqueued.contains(sequence);
                }
            }
            if missing {
                Arc::make_mut(&mut contents.refused).extend(sequences);
                return Err(NotCanceled::Missing);
            }
            for (sequence, due) in waiting {
                contents.remove(sequence);
                Arc::make_mut(&mut contents.canceled).insert(sequence, due);
            }
            Ok(())
        })
    }

    /// Extends the lock of each of `tokens` to the queue's lock duration from now and returns when
    /// it ends, or changes nothing and returns `None` when one is lost.
    pub(crate) fn renew(&self, node: &Node, tokens: &[[u8; 16]]) -> Option<SystemTime> {
        let renewed = self.change_node(node, |contents, now| {
            let locks = contents.locks(node, now);
            let held: Option<BTreeSet<i64>> =
                tokens.iter().map(|token| locked(&locks, token)).collect();
            let until = now + contents.queue.lock_duration;
            for sequence in held? {
                contents.update(sequence, |mut message| {
                    if let Some(lock) = &mut message.lock {
                        lock.until = until;
                    }
                    message
                });
            }
            Some(until)
        });
        renewed.flatten()
    }

    /// Settles the messages of `node` locked with `tokens` as `disposition` says, or changes
    /// nothing when a lock is lost. An abandon or a release skips the lost locks instead, and then
    /// counts no delivery. A token is a delivery tag, or the GUID a client read from one.
    pub(crate) fn dispose(
        &self,
        node: &Node,
        tokens: &[&[u8]],
        disposition: &Disposition,
    ) -> Result<(), Error> {
        if node.dead && matches!(disposition, Disposition::DeadLetter { .. }) {
            return Err(already_dead_error());
        }
        // Azure answers an abandon of a message whose lock is gone without an error.
        let lenient = matches!(disposition, Disposition::Abandon(_) | Disposition::Release);
        let settled = self.change_node(node, |contents, now| {
            let locks = contents.locks(node, now);
            let mut held = BTreeSet::new();
            let mut lost = false;
            for token in tokens {
                match locked(&locks, token) {
                    Some(sequence) => {
                        held.insert(sequence);
                    }
                    None if lenient => lost = true,
                    None => return false,
                }
            }
            let queue = Arc::clone(&contents.queue);
            for sequence in held {
                if matches!(disposition, Disposition::Complete) {
                    contents.remove(sequence);
                } else {
                    contents.update(sequence, |message| {
                        let deliveries = message.deliveries;
                        let mut settled = settle(message, disposition);
                        // Azure counts no delivery when the abandon also names a lost lock.
                        if lost {
                            settled.deliveries = deliveries;
                        }
                        if settled.deliveries > deliveries {
                            settled = limited(settled, &queue, now);
                        }
                        settled
                    });
                }
            }
            true
        });
        match settled {
            Some(true) => Ok(()),
            Some(false) => Err(lock_lost_error()),
            None => Err(error(AmqpError::NotFound, &missing_entity(&node.label))),
        }
    }
}

impl Contents {
    /// The next sequence number, which no message of the queue had before.
    fn next_sequence(&mut self) -> i64 {
        self.last = self.last.saturating_add(1);
        self.last
    }

    fn set(&mut self, message: Stored) {
        Arc::make_mut(&mut self.messages).insert(message.sequence, Arc::new(message));
    }

    fn remove(&mut self, sequence: i64) {
        Arc::make_mut(&mut self.messages).remove(&sequence);
    }

    /// Replaces the message `sequence` with what `change` makes of it.
    fn update(&mut self, sequence: i64, change: impl FnOnce(Stored) -> Stored) {
        if let Some(message) = self.messages.get(&sequence) {
            let next = change(Stored::clone(message));
            self.set(next);
        }
    }

    /// Adds `message` and returns its sequence number, or `None` when the queue drops it as a
    /// duplicate.
    fn push(&mut self, message: &Message, now: SystemTime) -> Option<i64> {
        // Azure gives a message it drops as a duplicate a sequence number too.
        let sequence = self.next_sequence();
        let queue = Arc::clone(&self.queue);
        if queue.requires_duplicate_detection {
            let window = queue.duplicate_window;
            let history = (&mut self.seen, &mut self.pruned);
            if is_duplicate(history, window, sequence, message, now) {
                return None;
            }
        }
        let header = message.header.clone().unwrap_or_default();
        let scheduled = scheduled_time(message);
        let pending = scheduled.is_some_and(|time| time > now);
        let life = life(message, now);
        self.set(Stored {
            sequence,
            topic_sequence: None,
            bare: message.bare().into(),
            enqueued: now,
            deliveries: 0,
            lock: None,
            state: if pending {
                State::Scheduled
            } else {
                State::Active
            },
            dead: false,
            scheduled,
            pending,
            was: None,
            life,
            expires: expiry(now, life).filter(|_| !pending),
            durable: header.durable,
            priority: header.priority.0,
            ttl: header.ttl,
        });
        Some(sequence)
    }

    /// Enqueues the messages whose scheduled time has come, in the order of their scheduled times.
    /// Each gets a new sequence number, and its time to live counts from its scheduled time.
    fn activate(&mut self, now: SystemTime) {
        let mut due: Vec<_> = self
            .messages
            .values()
            .filter(|message| message.pending)
            .filter_map(|message| Some((message.scheduled?, message.sequence)))
            .filter(|(scheduled, _)| *scheduled <= now)
            .collect();
        due.sort_unstable();
        for (scheduled, was) in due {
            let sequence = self.next_sequence();
            self.update(was, |mut message| {
                message.sequence = sequence;
                message.pending = false;
                message.was = Some(was);
                message.enqueued = scheduled;
                message.expires = expiry(scheduled, message.life);
                message
            });
            self.remove(was);
        }
    }

    /// Lets the scheduled times, the locks and the delivery limit take effect at the service time
    /// `now`. An expired message leaves the queue only when `expire` is true.
    pub(crate) fn sweep(&mut self, now: SystemTime, expire: bool) {
        self.activate(now);
        let changes: Vec<_> = self
            .messages
            .values()
            .filter_map(|message| match passed(message, &self.queue, now, expire) {
                Passed::Nothing => None,
                Passed::Changed(next) => Some((message.sequence, Some(next))),
                Passed::Dropped => Some((message.sequence, None)),
            })
            .collect();
        for (sequence, next) in changes {
            match next {
                Some(next) => self.set(next),
                None => self.remove(sequence),
            }
        }
    }

    /// Ends every lock without counting a delivery. A deferred message stays deferred.
    pub(crate) fn unlock(&mut self) {
        let locked: Vec<_> = self
            .messages
            .values()
            .filter(|message| message.lock.is_some())
            .map(|message| message.sequence)
            .collect();
        for sequence in locked {
            self.update(sequence, |message| Stored {
                lock: None,
                ..message
            });
        }
    }

    /// Moves the expired `message` to the dead-letter queue, or drops it, as the queue does.
    fn expire(&mut self, message: &Stored) {
        match expired(message.clone(), &self.queue) {
            Some(dead) => self.set(dead),
            None => self.remove(message.sequence),
        }
    }

    /// The number of each message of `node` that is locked at the service time `now`, by its lock
    /// token.
    fn locks(&self, node: &Node, now: SystemTime) -> BTreeMap<[u8; 16], i64> {
        let lock = |message: &Arc<Stored>| {
            let lock = message.lock.as_ref().filter(|lock| lock.until > now)?;
            (message.dead == node.dead).then_some((lock.token, message.sequence))
        };
        self.messages.values().filter_map(lock).collect()
    }
}

/// The number of the message that `locks` has for `token`, a delivery tag or the GUID a client read
/// from one.
fn locked(locks: &BTreeMap<[u8; 16], i64>, token: &[u8]) -> Option<i64> {
    let holds = |token: &[u8]| locks.get(<&[u8; 16]>::try_from(token).ok()?).copied();
    holds(token).or_else(|| holds(&guid_order(token)))
}

/// `message`, whose lock ends, after a settlement that keeps it.
fn settle(mut message: Stored, disposition: &Disposition) -> Stored {
    message.lock = None;
    match disposition {
        // A released message is unchanged at the node, and its delivery count isn't incremented
        // (OASIS AMQP 1.0 Messaging
        // [section 3.4.4](http://docs.oasis-open.org/amqp/core/v1.0/os/amqp-core-messaging-v1.0-os.html#type-released)).
        Disposition::Complete | Disposition::Release => {}
        Disposition::Abandon(changes) => {
            message.bare = with_properties(&message.bare, changes.clone());
            if !message.dead {
                message.deliveries = message.deliveries.saturating_add(1);
            }
        }
        Disposition::Defer(changes) => {
            message.bare = with_properties(&message.bare, changes.clone());
            message.state = State::Deferred;
            message.deliveries = message.deliveries.saturating_add(1);
        }
        Disposition::DeadLetter {
            reason,
            description,
            changes,
        } => {
            return dead_letter(
                message,
                reason.clone(),
                description.clone(),
                changes.clone(),
            );
        }
    }
    message
}

/// Whether a duplicate detection window of `window` still covers an ID accepted at `accepted`.
fn remembers(window: Duration, accepted: SystemTime, now: SystemTime) -> bool {
    accepted.checked_add(window).is_none_or(|end| now < end)
}

/// The IDs that a queue or a topic accepted, by when, and the sequence number at which it last
/// removed the ones it no longer needs.
type History<'a> = (&'a mut Arc<BTreeMap<Arc<str>, SystemTime>>, &'a mut i64);

/// Whether `message`, with the number `sequence`, repeats the ID of one accepted inside `window`.
/// When it doesn't, its ID is remembered.
fn is_duplicate(
    (seen, pruned): History<'_>,
    window: Duration,
    sequence: i64,
    message: &Message,
    now: SystemTime,
) -> bool {
    if sequence - *pruned >= PRUNE_EVERY {
        *pruned = sequence;
        Arc::make_mut(seen).retain(|_, accepted| remembers(window, *accepted, now));
    }
    let Some(id) = message_id(message) else {
        return false;
    };
    let id: Arc<str> = id.to_lowercase().into();
    if seen
        .get(&id)
        .is_some_and(|accepted| remembers(window, *accepted, now))
    {
        return true;
    }
    Arc::make_mut(seen).insert(id, now);
    false
}

/// The shorter of two times to live, either of which may be no limit.
fn shortest(left: Option<Duration>, right: Option<Duration>) -> Option<Duration> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

impl TopicContents {
    /// Takes `message` at `now` and returns the sequence number the topic gave it, or `None` when
    /// it dropped the message as a duplicate. A message scheduled for later waits in the topic, and
    /// any other goes to the subscriptions at once.
    pub(crate) fn take(
        &mut self,
        message: &Message,
        now: SystemTime,
        newid: &mut dyn FnMut() -> [u8; 16],
    ) -> Option<i64> {
        // Azure gives a message it drops as a duplicate a sequence number too.
        self.last = self.last.saturating_add(1);
        let sequence = self.last;
        let topic = Arc::clone(&self.topic);
        if topic.requires_duplicate_detection {
            let history = (&mut self.seen, &mut self.pruned);
            if is_duplicate(history, topic.duplicate_window, sequence, message, now) {
                return None;
            }
        }
        let header = message.header.clone().unwrap_or_default();
        let scheduled = scheduled_time(message);
        let pending = scheduled.is_some_and(|time| time > now);
        // The topic's default time to live shortens a longer one, and the header says so.
        let own = life(message, now);
        let lives = shortest(own, topic.default_ttl);
        let ttl = if lives == own {
            header.ttl
        } else {
            lives.map(|lives| u32::try_from(lives.as_millis()).unwrap_or(u32::MAX))
        };
        let stored = Stored {
            sequence,
            topic_sequence: Some(sequence),
            bare: message.bare().into(),
            enqueued: now,
            deliveries: 0,
            lock: None,
            state: if pending {
                State::Scheduled
            } else {
                State::Active
            },
            dead: false,
            scheduled,
            pending,
            was: None,
            life: lives,
            expires: None,
            durable: header.durable,
            priority: header.priority.0,
            ttl,
        };
        if pending {
            Arc::make_mut(&mut self.pending).insert(sequence, Arc::new(stored));
        } else {
            self.deliver(&stored, message, newid);
        }
        Some(sequence)
    }

    /// Gives the scheduled messages whose time has come to the subscriptions that exist now, in
    /// the order of their scheduled times. Each gets a new sequence number of the topic, and keeps
    /// the state `Scheduled`.
    pub(crate) fn activate(&mut self, now: SystemTime, newid: &mut dyn FnMut() -> [u8; 16]) {
        let mut due: Vec<_> = self
            .pending
            .values()
            .filter_map(|message| Some((message.scheduled?, message.sequence)))
            .filter(|(scheduled, _)| *scheduled <= now)
            .collect();
        if due.is_empty() {
            return;
        }
        due.sort_unstable();
        for (scheduled, was) in due {
            let Some(waiting) = Arc::make_mut(&mut self.pending).remove(&was) else {
                continue;
            };
            self.last = self.last.saturating_add(1);
            let mut stored = Stored::clone(&waiting);
            stored.sequence = self.last;
            stored.topic_sequence = Some(self.last);
            stored.enqueued = scheduled;
            stored.pending = false;
            stored.was = Some(was);
            if let Ok(message) = Message::decode(&stored.bare) {
                self.deliver(&stored, &message, newid);
            }
        }
    }

    /// Removes the scheduled messages with the numbers `sequences`, or none when a number names no
    /// message that waits for its time, or the same one as another. As in Azure, a number of a
    /// refused cancel can't be canceled later.
    pub(crate) fn cancel(&mut self, sequences: &[i64]) -> Result<(), NotCanceled> {
        check_refused(&self.refused, sequences)?;
        let waits = |sequence: &i64| self.pending.contains_key(sequence);
        if has_repeats(sequences) || !sequences.iter().all(waits) {
            Arc::make_mut(&mut self.refused).extend(sequences);
            return Err(NotCanceled::Missing);
        }
        for sequence in sequences {
            Arc::make_mut(&mut self.pending).remove(sequence);
        }
        Ok(())
    }

    /// Gives each subscription the copies of `stored`, the bare `message`, that its rules select.
    fn deliver(&mut self, stored: &Stored, message: &Message, newid: &mut dyn FnMut() -> [u8; 16]) {
        if self.subscriptions.is_empty() {
            return;
        }
        let facts = rules::facts(message, stored.sequence, stored.enqueued);
        for contents in Arc::make_mut(&mut self.subscriptions).values_mut() {
            let dead_letter = contents.queue.dead_letter_on_filter_exceptions;
            let copies = rules::copies(&contents.rules, message, &facts, dead_letter, newid);
            for copy in copies {
                contents.add_copy(stored, copy);
            }
        }
    }
}

impl Contents {
    /// Adds a copy of the topic's message `source` to the subscription. Its time to live is the
    /// shorter of its own and the subscription's default.
    fn add_copy(&mut self, source: &Stored, copy: Delivery) {
        let sequence = self.next_sequence();
        let (bare, set_life, dead) = match copy {
            Delivery::Deliver { bare, life } => (bare, life, None),
            Delivery::DeadLetter {
                bare,
                reason,
                description,
            } => (bare, None, Some((reason, description))),
        };
        let own = set_life.or(source.life);
        let life = shortest(own, self.queue.default_ttl);
        let ttl = if life == source.life {
            source.ttl
        } else {
            life.map(|life| u32::try_from(life.as_millis()).unwrap_or(u32::MAX))
        };
        let stored = Stored {
            sequence,
            topic_sequence: source.topic_sequence,
            bare: bare.map_or_else(|| Arc::clone(&source.bare), Arc::from),
            enqueued: source.enqueued,
            deliveries: 0,
            lock: None,
            state: source.state,
            dead: false,
            scheduled: source.scheduled,
            pending: false,
            was: None,
            life,
            expires: expiry(source.enqueued, life),
            durable: source.durable,
            priority: source.priority,
            ttl,
        };
        let stored = match dead {
            None => stored,
            Some((reason, description)) => {
                let source = vec![(
                    "DeadLetterSource".to_owned(),
                    SimpleValue::String("FilteringEngine".to_owned()),
                )];
                dead_letter(stored, Some(reason.to_owned()), Some(description), source)
            }
        };
        self.set(stored);
    }
}

/// Whether a receiver could get `message`, which isn't locked, if it hasn't expired.
fn is_receivable(message: &Stored) -> bool {
    !message.dead && !message.pending && message.state != State::Deferred
}

/// `message`, whose delivery just failed, or its dead-lettered form when that was the last delivery
/// that `queue` allows. The limit applies only here, so a message that waits in a queue whose limit
/// an update lowers is delivered once more. Azure did that in runs that abandoned the message.
fn limited(message: Stored, queue: &Queue, now: SystemTime) -> Stored {
    if !is_receivable(&message)
        || has_expired(&message, now)
        || message.deliveries < queue.max_delivery_count
    {
        return message;
    }
    let reason = "MaxDeliveryCountExceeded".to_owned();
    let description = format!(
        "Message could not be consumed after {} delivery attempts.",
        queue.max_delivery_count
    );
    dead_letter(message, Some(reason), Some(description), Vec::new())
}

/// What the end of its lock, with the delivery it counts, and its expiry when `expire` is true do
/// to `message` at the service time `now`.
fn passed(message: &Stored, queue: &Queue, now: SystemTime, expire: bool) -> Passed {
    let lock = message.lock.as_ref();
    let ended = lock.is_some_and(|lock| lock.until <= now);
    let leaves =
        expire && (ended || lock.is_none()) && is_receivable(message) && has_expired(message, now);
    // Most messages stay as they are at most checks, so only one that changes is cloned.
    if !(ended || leaves) {
        return Passed::Nothing;
    }
    let mut next = message.clone();
    next.lock = None;
    if ended && !message.dead {
        next.deliveries = next.deliveries.saturating_add(1);
    }
    if leaves {
        return expired(next, queue).map_or(Passed::Dropped, Passed::Changed);
    }
    Passed::Changed(if ended {
        limited(next, queue, now)
    } else {
        next
    })
}

fn has_expired(message: &Stored, now: SystemTime) -> bool {
    message.expires.is_some_and(|expires| expires <= now)
}

/// The dead-lettered `message`, which expired, or `None` when its queue drops expired messages.
fn expired(message: Stored, queue: &Queue) -> Option<Stored> {
    queue.dead_letter_on_expiry.then(|| {
        dead_letter(
            message,
            Some("TTLExpiredException".to_owned()),
            Some("The message expired and was dead lettered.".to_owned()),
            Vec::new(),
        )
    })
}

/// How long `message`, sent at `now`, lives after it's enqueued: the `ttl` of its header, or the
/// time from its creation, or from `now`, to its absolute expiry time. The largest `ttl` stands
/// for any longer time (`AmqpMessageConverter.cs` in the released .NET client caps it there and
/// sets the absolute expiry time), so the absolute expiry time decides then.
fn life(message: &Message, now: SystemTime) -> Option<Duration> {
    let ttl = message.header.as_ref().and_then(|header| header.ttl);
    let absolute = || {
        let properties = message.properties.as_ref()?;
        let expiry = properties.absolute_expiry_time.as_ref()?.milliseconds();
        let creation = properties
            .creation_time
            .as_ref()
            .map_or_else(|| timestamp(now).milliseconds(), Timestamp::milliseconds);
        let millis = expiry.saturating_sub(creation);
        Some(Duration::from_millis(u64::try_from(millis).unwrap_or(0)))
    };
    let header = ttl.map(|ttl| Duration::from_millis(u64::from(ttl)));
    if ttl == Some(u32::MAX) {
        absolute().or(header)
    } else {
        header.or_else(absolute)
    }
}

/// When a message enqueued at `enqueued` that lives for `life` expires. A time that the clock
/// can't represent never comes.
fn expiry(enqueued: SystemTime, life: Option<Duration>) -> Option<SystemTime> {
    enqueued.checked_add(life?)
}

/// `message` in its queue's dead-letter queue, with the reason and description as application
/// properties, beside `changes`.
fn dead_letter(
    mut message: Stored,
    reason: Option<String>,
    description: Option<String>,
    mut changes: Changes,
) -> Stored {
    for (name, value) in [(REASON, reason), (DESCRIPTION, description)] {
        changes.extend(value.map(|value| (name.to_owned(), SimpleValue::String(value))));
    }
    message.bare = with_properties(&message.bare, changes);
    message.dead = true;
    message.state = State::Active;
    message.lock = None;
    message
}

/// `bare` with `changes` set as application properties. A queue stores only messages that decode,
/// and every [`SimpleValue`] encodes, so neither failure that keeps `bare` as it is can happen.
fn with_properties(bare: &Arc<[u8]>, changes: Changes) -> Arc<[u8]> {
    if changes.is_empty() {
        return Arc::clone(bare);
    }
    let Ok(message) = Message::decode(bare) else {
        return Arc::clone(bare);
    };
    let mut properties = message.application_properties.clone().unwrap_or_default();
    for (name, value) in changes {
        properties.0.insert(name, value);
    }
    message
        .bare_with(&ApplicationProperties(properties.0))
        .map_or_else(|_unencodable| Arc::clone(bare), Arc::from)
}

/// The application properties that a settlement sets, or the problem with one that isn't a simple
/// AMQP value.
pub(crate) fn changes_of(properties: Vec<(String, Value)>) -> Result<Changes, String> {
    properties
        .into_iter()
        .map(|(name, value)| {
            let value = SimpleValue::try_from(value).map_err(|_compound| {
                format!("The property '{name}' must be a simple value, not a list, map or array.")
            })?;
            Ok((name, value))
        })
        .collect()
}

/// The message a client receives for `message`, locked until `until` when it is.
pub(crate) fn outgoing(message: &Stored, until: Option<SystemTime>) -> Outgoing {
    let header = Header {
        durable: message.durable,
        priority: message.priority.into(),
        ttl: message.ttl,
        delivery_count: message.deliveries,
        ..Header::default()
    };
    let mut annotations = OrderedMap::new();
    let mut annotate = |name: &str, value: Value| {
        annotations.insert(OwnedKey::Symbol(Symbol::from(name)), value);
    };
    annotate("x-opt-sequence-number", Value::Long(message.sequence));
    if let Some(sequence) = message.topic_sequence {
        annotate("x-opt-enqueue-sequence-number", Value::Long(sequence));
    }
    annotate(
        "x-opt-enqueued-time",
        Value::Timestamp(timestamp(message.enqueued)),
    );
    if let Some(until) = until {
        annotate("x-opt-locked-until", Value::Timestamp(timestamp(until)));
    }
    // An AMQP int: the released .NET client unboxes the annotation straight to its int enum
    // `ServiceBusMessageState` (`State` in
    // [ServiceBusReceivedMessage.cs](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Primitives/ServiceBusReceivedMessage.cs#L435-L445)),
    // which fails for a long.
    annotate("x-opt-message-state", Value::Int(message.state as i32));
    if let Some(time) = message.scheduled {
        annotate(SCHEDULED_ANNOTATION, Value::Timestamp(timestamp(time)));
    }
    Outgoing::new(header, message.bare.to_vec()).with_annotations(MessageAnnotations(annotations))
}

pub(crate) fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Symbol(symbol) => Some(symbol.as_str().to_owned()),
        _ => None,
    }
}

/// The text of the optional field `name`, which is absent when it is null, or the problem with a
/// value that isn't text.
pub(crate) fn optional_text(name: &str, value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match text(value) {
            Some(text) => Ok(Some(text)),
            None => Err(format!("The {name} must be a string.")),
        },
    }
}

/// The bytes of a GUID in the order .NET's `Guid(byte[])` reads them, which a client that read
/// a lock token from a delivery tag sends back as an AMQP UUID.
pub(crate) fn guid_order(token: &[u8]) -> Vec<u8> {
    let mut bytes = token.to_vec();
    if bytes.len() == 16 {
        bytes[0..4].reverse();
        bytes[4..6].reverse();
        bytes[6..8].reverse();
    }
    bytes
}

pub(crate) fn message_id(message: &Message) -> Option<String> {
    Some(match message.properties.as_ref()?.message_id.as_ref()? {
        MessageId::String(id) => id.clone(),
        MessageId::Ulong(id) => id.to_string(),
        MessageId::Uuid(id) => format!("{id:?}"),
        MessageId::Binary(id) => format!("{id:?}"),
    })
}

/// The time `message` is scheduled for, when it has one that [`unserved`] accepts.
pub(crate) fn scheduled_time(message: &Message) -> Option<SystemTime> {
    let annotations = message.annotations.as_ref()?;
    annotations
        .0
        .iter()
        .find_map(|(name, value)| match (name, value) {
            (OwnedKey::Symbol(name), Value::Timestamp(time))
                if name.as_str() == SCHEDULED_ANNOTATION =>
            {
                system_time(time)
            }
            _ => None,
        })
}

/// The time `time` names, or `None` when the clock of this platform can't represent it.
fn system_time(time: &Timestamp) -> Option<SystemTime> {
    let millis = u64::try_from(time.milliseconds()).unwrap_or(0);
    UNIX_EPOCH.checked_add(Duration::from_millis(millis))
}

/// What `message` asks for that a queue here doesn't do, when it asks for something: a message
/// annotation other than a scheduled enqueue time, such as a partition key, or a scheduled enqueue
/// time that isn't a timestamp or that the clock can't represent.
pub(crate) fn unserved(message: &Message) -> Option<String> {
    if message.format != 0 {
        return Some(format!("messages in the format {:#x}", message.format));
    }
    let annotations = message.annotations.as_ref()?;
    annotations.0.iter().find_map(|(name, value)| match name {
        OwnedKey::Symbol(name) if name.as_str() == SCHEDULED_ANNOTATION => match value {
            Value::Timestamp(time) if system_time(time).is_none() => Some(format!(
                "a scheduled enqueue time of {} milliseconds",
                time.milliseconds()
            )),
            Value::Timestamp(_) => None,
            _ => Some(format!(
                "the message annotation {SCHEDULED_ANNOTATION} with a value that isn't a timestamp"
            )),
        },
        OwnedKey::Symbol(name) => Some(format!("the message annotation {}", name.as_str())),
        OwnedKey::Ulong(number) => Some(format!("the message annotation {number}")),
    })
}

pub(crate) fn lock_lost_error() -> Error {
    error(
        ErrorCondition::Custom(Symbol::from(LOCK_LOST)),
        "The lock on the message expired or was lost, so another receiver can receive it.",
    )
}

fn already_dead_error() -> Error {
    error(
        AmqpError::NotAllowed,
        "A message in a dead-letter queue can't be dead-lettered.",
    )
}
