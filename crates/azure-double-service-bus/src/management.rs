//! The requests a client sends to a queue's or a subscription's `$management` node: they peek,
//! schedule and cancel messages, renew locks, and receive and settle deferred messages. A topic's
//! node schedules and cancels, and a subscription's also adds, removes and lists rules.
//!
//! Microsoft documents them in [AMQP 1.0 in Microsoft Azure Service Bus: request-response-based
//! operations](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-request-response),
//! which also gives the rule operations' maps.

use std::collections::BTreeSet;
use std::time::SystemTime;

use azure_double_amqp::serde_amqp::Value;
use azure_double_amqp::types::definitions::AmqpError;
use azure_double_amqp::types::primitives::{Array, Binary, OrderedMap, Symbol, Uuid};
use azure_double_amqp::{Message, Response, timestamp};

use crate::bus::{Bus, Stored};
use crate::messages::{
    Changes, Disposition, Kind, NoMessage, Node, NotCanceled, SCHEDULED_ANNOTATION, Taken,
    changes_of, optional_text, outgoing, scheduled_time, text, unserved,
};
use crate::rules::{self, Rule};

/// The `errorCondition` of a failed request for a sequence number that names no message the
/// operation can take, which the released .NET client reports as `MessageNotFound`
/// (`AmqpExceptionHelper.cs` in
/// [Azure.Messaging.ServiceBus](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpExceptionHelper.cs#L149-L177)).
pub(crate) const MESSAGE_NOT_FOUND: &str = "com.microsoft:message-not-found";
/// The most bytes of encoded messages that the answer to a peek carries, unless its first message
/// alone is larger.
const MAX_PEEK_BYTES: usize = 1024 * 1024;

const REASON: &str = "deadletter-reason";
const DESCRIPTION: &str = "deadletter-description";
const PROPERTIES: &str = "properties-to-modify";
/// The condition of the answer to an `add-rule` request for a name the subscription has, which the
/// released .NET client reports as `MessagingEntityAlreadyExists`.
const ALREADY_EXISTS: &str = "com.microsoft:entity-already-exists";
const NOT_FOUND: &str = "amqp:not-found";
const NOT_ALLOWED: &str = "amqp:not-allowed";
/// What Azure answers to an `add-rule` request with a filter or an action it refuses, as the
/// `rule-manager` scenario recorded it.
const UNABLE: &str = "The service was unable to process the request; please retry the operation.";

/// The response that refuses a request.
struct Refused(Box<Response>);

/// A request on the `$management` node of `node`.
struct Request<'a> {
    bus: &'a Bus,
    node: &'a Node,
    body: Option<&'a OrderedMap<Value, Value>>,
}

/// Answers `message`, a request on the `$management` node of `node`.
pub(crate) fn answer(bus: &Bus, node: &Node, message: &Message) -> Response {
    let request = Request {
        bus,
        node,
        body: match message.value() {
            Some(Value::Map(map)) => Some(map),
            _ => None,
        },
    };
    let operation = message.operation().unwrap_or_default();
    let answered = match operation {
        "com.microsoft:peek-message" => request.peek(),
        "com.microsoft:schedule-message" => request.schedule(),
        "com.microsoft:cancel-scheduled-message" => request.cancel(),
        "com.microsoft:renew-lock" => request.renew(),
        "com.microsoft:receive-by-sequence-number" => request.receive_deferred(),
        "com.microsoft:update-disposition" => request.settle(),
        "com.microsoft:add-rule" => request.add_rule(),
        "com.microsoft:remove-rule" => request.remove_rule(),
        "com.microsoft:enumerate-rules" => request.enumerate_rules(),
        _ => Err(refused(
            501,
            format!("Azure Double doesn't serve the operation '{operation}'."),
        )),
    };
    answered.unwrap_or_else(|refused| *refused.0)
}

impl Request<'_> {
    /// Refuses a request that only a subscription serves.
    fn subscription(&self) -> Result<(), Refused> {
        if self.node.kind == Kind::Subscription && !self.node.dead {
            Ok(())
        } else {
            Err(refused(
                501,
                "Azure Double serves rule operations on a subscription's $management node only.",
            ))
        }
    }

    /// Refuses a request that a topic's node doesn't serve.
    fn not_topic(&self) -> Result<(), Refused> {
        if self.node.kind == Kind::Topic {
            return Err(refused(
                501,
                "Azure Double serves only peeks, schedules and cancels on a topic's $management node.",
            ));
        }
        Ok(())
    }

    /// Refuses a request that Azure fails on a subscription's node.
    fn not_subscription(&self) -> Result<(), Refused> {
        if self.node.kind == Kind::Subscription {
            return Err(refused(500, UNABLE));
        }
        Ok(())
    }

    /// Adds the rule the request describes, beside the subscription's others, `$Default` too.
    fn add_rule(&self) -> Result<Response, Refused> {
        self.subscription()?;
        let name = self
            .field("rule-name")
            .and_then(text)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| bad_request("The request has no rule-name."))?;
        let Some(Value::Map(description)) = self.field("rule-description") else {
            return Err(bad_request("The request has no rule-description."));
        };
        let label = format!("{}|{name}", self.node.label);
        let added = self.bus.change_node(self.node, |contents, now| {
            let rule = rules::from_amqp(&name, description, now).map_err(|_refused| UNABLE)?;
            if contents
                .rules
                .iter()
                .any(|rule| rule.name.eq_ignore_ascii_case(&name))
            {
                return Err("exists");
            }
            std::sync::Arc::make_mut(&mut contents.rules).push(rule);
            Ok(())
        });
        match added.ok_or_else(queue_gone)? {
            Ok(()) => Ok(ok(Value::Null)),
            Err("exists") => Err(refused_with(
                409,
                ALREADY_EXISTS,
                format!("The messaging entity '{label}' already exists."),
            )),
            Err(_) => Err(refused(500, UNABLE)),
        }
    }

    /// Removes the rule the request names.
    fn remove_rule(&self) -> Result<Response, Refused> {
        self.subscription()?;
        let name = self
            .field("rule-name")
            .and_then(text)
            .ok_or_else(|| bad_request("The request has no rule-name."))?;
        let removed = self.bus.change_node(self.node, |contents, _| {
            let index = contents
                .rules
                .iter()
                .position(|rule| rule.name.eq_ignore_ascii_case(&name))?;
            std::sync::Arc::make_mut(&mut contents.rules).remove(index);
            Some(())
        });
        removed.ok_or_else(queue_gone)?.ok_or_else(|| {
            refused_with(
                404,
                NOT_FOUND,
                format!(
                    "The messaging entity '{}|{name}' could not be found.",
                    self.node.label
                ),
            )
        })?;
        Ok(ok(Value::Null))
    }

    /// Lists at most `top` of the subscription's rules after the first `skip`, in the order of
    /// their names without regard to case.
    fn enumerate_rules(&self) -> Result<Response, Refused> {
        self.subscription()?;
        let top = usize::try_from(self.number("top")?)
            .map_err(|_negative| bad_request("The top must not be negative."))?;
        let skip = usize::try_from(self.number("skip")?)
            .map_err(|_negative| bad_request("The skip must not be negative."))?;
        let rules: Vec<Rule> = self
            .bus
            .change_node(self.node, |contents, _| contents.rules.to_vec())
            .ok_or_else(queue_gone)?;
        let mut rules: Vec<&Rule> = rules.iter().collect();
        rules.sort_by_key(|rule| rule.name.to_lowercase());
        let listed: Vec<Value> = rules
            .into_iter()
            .skip(skip)
            .take(top)
            .map(|rule| map(vec![("rule-description", rules::amqp_description(rule))]))
            .collect();
        if listed.is_empty() {
            return Ok(Response::new(204, Value::Null));
        }
        Ok(ok(map(vec![("rules", Value::List(listed))])))
    }

    fn peek(&self) -> Result<Response, Refused> {
        self.refuse("session-id", "a peek")?;
        if self.field("omit-message-body") != Some(&Value::Bool(false)) {
            self.refuse("omit-message-body", "a peek")?;
        }
        let from = self.number("from-sequence-number")?;
        let count = usize::try_from(self.number("message-count")?)
            .ok()
            .filter(|count| *count > 0)
            .ok_or_else(|| bad_request("The message-count must be positive."))?;
        // A topic keeps no messages a receiver can peek, as the `missing-entities` scenario
        // recorded it.
        if self.node.kind == Kind::Topic {
            return Ok(Response::new(204, Value::Null));
        }
        let found = self
            .bus
            .peek(self.node, from, count)
            .ok_or_else(queue_gone)?;
        let mut size = 0;
        let mut messages = Vec::new();
        for message in &found {
            let bytes = encoded(message, None);
            size += bytes.len();
            if size > MAX_PEEK_BYTES && !messages.is_empty() {
                break;
            }
            messages.push(map(vec![("message", Value::Binary(bytes))]));
        }
        if messages.is_empty() {
            return Ok(Response::new(204, Value::Null));
        }
        Ok(ok(map(vec![("messages", Value::List(messages))])))
    }

    fn schedule(&self) -> Result<Response, Refused> {
        self.not_subscription()?;
        if self.node.dead {
            return Err(refused(
                501,
                "Azure Double doesn't serve scheduling a message on a dead-letter queue.",
            ));
        }
        let messages = self
            .items("messages")?
            .into_iter()
            .map(scheduled_message)
            .collect::<Result<Vec<_>, _>>()?;
        let numbers = if self.node.kind == Kind::Topic {
            self.bus.publish(self.node, &messages)
        } else {
            self.bus.enqueue(self.node, &messages)
        };
        let numbers = numbers.ok_or_else(queue_gone)?;
        let numbers: Vec<_> = numbers
            .into_iter()
            .map(|sequence| Value::Long(sequence.unwrap_or(0)))
            .collect();
        let numbers = Value::Array(Array::from(numbers));
        Ok(ok(map(vec![("sequence-numbers", numbers)])))
    }

    /// Removes every message the request names, or none when a number names no message that a
    /// client scheduled. A message whose scheduled time has come stays in the queue. A canceled
    /// message can be canceled again only in a queue, and only until its scheduled time.
    fn cancel(&self) -> Result<Response, Refused> {
        self.not_subscription()?;
        let numbers = self.numbers("sequence-numbers")?;
        let canceled = if self.node.kind == Kind::Topic {
            self.bus.cancel_topic(self.node, &numbers)
        } else {
            self.bus.cancel(self.node, &numbers)
        };
        canceled
            .ok_or_else(queue_gone)?
            .map_err(|refused| match refused {
                NotCanceled::Missing => messages_not_found(),
                NotCanceled::Refused(sequence) => refused_before(sequence),
            })?;
        Ok(ok(Value::Null))
    }

    /// Renews every lock the request names, or none when one is lost.
    fn renew(&self) -> Result<Response, Refused> {
        self.not_topic()?;
        let tokens = self.lock_tokens()?;
        let until = self.bus.renew(self.node, &tokens).ok_or_else(lock_lost)?;
        let expirations = vec![Value::Timestamp(timestamp(until)); tokens.len()];
        let expirations = Value::Array(Array::from(expirations));
        Ok(ok(map(vec![("expirations", expirations)])))
    }

    /// Receives every deferred message the request names, or none.
    fn receive_deferred(&self) -> Result<Response, Refused> {
        self.not_topic()?;
        self.refuse("session-id", "a receive by sequence number")?;
        let settled = match self.number("receiver-settle-mode")? {
            0 => true,
            1 => false,
            _ => return Err(bad_request("The receiver-settle-mode must be 0 or 1.")),
        };
        let numbers = distinct(self.numbers("sequence-numbers")?);
        let taken = self
            .bus
            .receive_deferred(self.node, &numbers, settled)
            .ok_or_else(queue_gone)?
            .map_err(|NoMessage| messages_not_found())?;
        let item = |(message, lock): &Taken| {
            let bytes = encoded(message, lock.as_ref().map(|lock| lock.until));
            let mut item = vec![("message", Value::Binary(bytes))];
            if let Some(lock) = lock {
                item.push(("lock-token", Value::Uuid(Uuid::from(lock.token))));
            }
            map(item)
        };
        let received = taken.iter().map(item).collect();
        Ok(ok(map(vec![("messages", Value::List(received))])))
    }

    /// Settles every message the request names, or none when a lock is lost. An abandon skips the
    /// lost locks instead. A lock token names one message, so a `session-id`, which the released
    /// JavaScript client sends for a deferred message (`updateDispositionStatus` in
    /// [managementClient.ts](https://github.com/Azure/azure-sdk-for-js/blob/@azure/service-bus_7.9.5/sdk/servicebus/service-bus/src/core/managementClient.ts#L966-L967)),
    /// changes nothing.
    fn settle(&self) -> Result<Response, Refused> {
        self.not_topic()?;
        let tokens = self.lock_tokens()?;
        let status = self.field("disposition-status").and_then(text);
        let status = status.unwrap_or_default().to_ascii_lowercase();
        let unused: &[&str] = match status.as_str() {
            "suspended" => &[],
            "completed" => &[REASON, DESCRIPTION, PROPERTIES],
            _ => &[REASON, DESCRIPTION],
        };
        let changes = self.changes()?;
        for name in unused {
            self.refuse(name, "this disposition-status")?;
        }
        let disposition = match status.as_str() {
            "completed" => Disposition::Complete,
            "abandoned" => Disposition::Abandon(changes),
            "defered" | "deferred" => Disposition::Defer(changes),
            "suspended" if self.node.dead => {
                return Err(bad_request(
                    "A message in a dead-letter queue can't be dead-lettered.",
                ));
            }
            "suspended" => Disposition::DeadLetter {
                reason: self.optional_text(REASON)?,
                description: self.optional_text(DESCRIPTION)?,
                changes,
            },
            _ => return Err(bad_request("The disposition-status isn't served.")),
        };
        let tokens: Vec<&[u8]> = tokens.iter().map(<[u8; 16]>::as_slice).collect();
        self.bus
            .dispose(self.node, &tokens, &disposition)
            .map_err(|refused| {
                if refused.condition == AmqpError::NotFound.into() {
                    queue_gone()
                } else {
                    lock_lost()
                }
            })?;
        Ok(ok(Value::Null))
    }

    fn field(&self, name: &str) -> Option<&Value> {
        field(self.body?, name)
    }

    /// Whether the request has a value for `name`, which null, an empty string and an empty map
    /// aren't.
    fn has(&self, name: &str) -> bool {
        match self.field(name) {
            None | Some(Value::Null) => false,
            Some(Value::String(text)) => !text.is_empty(),
            Some(Value::Map(map)) => !map.is_empty(),
            Some(_) => true,
        }
    }

    /// Refuses a request that has a value for `name`, which `what` can't use.
    fn refuse(&self, name: &str, what: &str) -> Result<(), Refused> {
        if self.has(name) {
            return Err(refused(
                501,
                format!("Azure Double doesn't serve {name} with {what}."),
            ));
        }
        Ok(())
    }

    fn optional_text(&self, name: &str) -> Result<Option<String>, Refused> {
        optional_text(name, self.field(name)).map_err(bad_request)
    }

    fn number(&self, name: &str) -> Result<i64, Refused> {
        self.field(name)
            .and_then(number)
            .ok_or_else(|| bad_request(format!("The {name} must be an integer.")))
    }

    /// The values that the array or list `name` holds, of which it has at least one.
    fn items(&self, name: &str) -> Result<Vec<&Value>, Refused> {
        let items: Vec<&Value> = match self.field(name) {
            Some(Value::Array(array)) => array.0.iter().collect(),
            Some(Value::List(list)) => list.iter().collect(),
            _ => Vec::new(),
        };
        if items.is_empty() {
            return Err(bad_request(format!("The request has no {name}.")));
        }
        Ok(items)
    }

    fn numbers(&self, name: &str) -> Result<Vec<i64>, Refused> {
        let numbers = self.items(name)?.into_iter().map(number).collect();
        let numbers: Option<Vec<i64>> = numbers;
        numbers.ok_or_else(|| bad_request(format!("The {name} must be integers.")))
    }

    fn lock_tokens(&self) -> Result<Vec<[u8; 16]>, Refused> {
        let tokens = self.items("lock-tokens")?.into_iter().map(|item| {
            let Value::Uuid(token) = item else {
                return Err(bad_request("The lock-tokens must be UUIDs."));
            };
            Ok(token.clone().into_inner())
        });
        tokens.collect()
    }

    fn changes(&self) -> Result<Changes, Refused> {
        let invalid = || bad_request("The properties-to-modify must be a map with string keys.");
        let properties = match self.field(PROPERTIES) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Map(map)) => map
                .iter()
                .map(|(name, value)| Some((text(name)?, value.clone())))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(invalid)?,
            Some(_) => return Err(invalid()),
        };
        changes_of(properties).map_err(bad_request)
    }
}

/// The value of `name` in `map`, whose key is a string or a symbol.
fn field<'a>(map: &'a OrderedMap<Value, Value>, name: &str) -> Option<&'a Value> {
    map.get(&Value::String(name.to_owned()))
        .or_else(|| map.get(&Value::Symbol(Symbol::from(name))))
}

/// The message that `item` of a schedule request holds.
fn scheduled_message(item: &Value) -> Result<Message, Refused> {
    let Value::Map(item) = item else {
        return Err(bad_request("Each message must be a map."));
    };
    let Some(Value::Binary(bytes)) = field(item, "message") else {
        return Err(bad_request("Each message must hold an encoded message."));
    };
    // The item's session-id repeats the session ID in the message, which a queue without sessions
    // stores.
    for name in ["partition-key", "via-partition-key"] {
        if field(item, name).is_some_and(|value| *value != Value::Null) {
            return Err(refused(
                501,
                format!("Azure Double doesn't serve scheduling a message with a {name}."),
            ));
        }
    }
    let message =
        Message::decode(bytes).map_err(|_problem| bad_request("A message doesn't decode."))?;
    match unserved(&message) {
        Some(feature) => Err(refused(
            501,
            format!("Azure Double doesn't serve {feature}."),
        )),
        None if scheduled_time(&message).is_none() => Err(bad_request(format!(
            "Each message must have the message annotation {SCHEDULED_ANNOTATION}."
        ))),
        None => Ok(message),
    }
}

/// The encoded message that a response carries for `message`. Its annotations always encode.
fn encoded(message: &Stored, until: Option<SystemTime>) -> Binary {
    Binary::from(outgoing(message, until).encode().unwrap_or_default())
}

/// `values` without the ones that repeat an earlier one.
fn distinct(mut values: Vec<i64>) -> Vec<i64> {
    let mut kept = BTreeSet::new();
    values.retain(|value| kept.insert(*value));
    values
}

pub(crate) fn map(entries: Vec<(&str, Value)>) -> Value {
    let mut map = OrderedMap::new();
    for (name, value) in entries {
        map.insert(Value::String(name.to_owned()), value);
    }
    Value::Map(map)
}

fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Long(number) => Some(*number),
        Value::Int(number) => Some(i64::from(*number)),
        Value::Uint(number) => Some(i64::from(*number)),
        Value::Ubyte(number) => Some(i64::from(*number)),
        Value::Ulong(number) => i64::try_from(*number).ok(),
        _ => None,
    }
}

fn ok(body: Value) -> Response {
    Response::new(200, body)
}

fn refused(code: i32, description: impl Into<String>) -> Refused {
    Refused(Box::new(
        Response::new(code, Value::Null).with_description(description),
    ))
}

fn refused_with(code: i32, condition: &str, description: impl Into<String>) -> Refused {
    let response = Response::new(code, Value::Null).with_condition(condition);
    Refused(Box::new(response.with_description(description)))
}

fn bad_request(description: impl Into<String>) -> Refused {
    refused(400, description)
}

fn queue_gone() -> Refused {
    refused(404, "The entity no longer exists.")
}

fn lock_lost() -> Refused {
    refused(410, "The lock supplied is invalid.")
}

/// What Azure answers to a cancel that names `sequence` after a refused one did. The released .NET
/// client reports it as an `InvalidOperationException`.
fn refused_before(sequence: i64) -> Refused {
    let description = format!(
        "The scheduled message with SequenceNumber = {sequence} is already being cancelled."
    );
    refused_with(400, NOT_ALLOWED, description)
}

/// What Azure answers to a request that names a sequence number no message it can take has.
fn messages_not_found() -> Refused {
    let description = "Messages not found. One or more sequence numbers missing.";
    refused_with(500, MESSAGE_NOT_FOUND, description)
}
