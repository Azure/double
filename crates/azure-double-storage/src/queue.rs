//! The Queue Storage operations selected from the pinned Queue Storage REST specification.

use std::fmt::Write as _;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::{Progress, Randomness, ServiceClock};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Ask, Call, Decision, Host, Plane, Principal, Refusal, Request, Response, Route, Stage, Verdict,
    resources, secret,
};
use azure_double_state::{Precondition, Store};

use super::accounts::Accounts;
use super::wire::{self, Metadata, Query, element, empty, error, set_header, xml};

const WEEK: u64 = 7 * 24 * 60 * 60;
const LAST_HTTP_DATE: Duration = Duration::from_secs(253_402_300_799);
const API_VERSION: &str = "2026-10-06";
/// The largest message text, in UTF-8 bytes, that Put Message and Update Message accept.
const MESSAGE_LIMIT: usize = 64 * 1024;

pub(super) fn routes() -> Vec<Route> {
    // The router matches paths and methods; the handler selects the query-based overload.
    vec![
        Route {
            id: "list",
            host: Host::Queue,
            method: Method::GET,
            path: "/{account}",
            operation: Some("Service_GetQueues"),
        },
        Route {
            id: "list-slash",
            host: Host::Queue,
            method: Method::GET,
            path: "/{account}/",
            operation: None,
        },
        Route {
            id: "create",
            host: Host::Queue,
            method: Method::PUT,
            path: "/{account}/{queue}",
            operation: Some("Queue_Create"),
        },
        Route {
            id: "set-metadata",
            host: Host::Queue,
            method: Method::PUT,
            path: "/{account}/{queue}",
            operation: Some("Queue_SetMetadata"),
        },
        Route {
            id: "properties",
            host: Host::Queue,
            method: Method::GET,
            path: "/{account}/{queue}",
            operation: Some("Queue_GetProperties"),
        },
        Route {
            id: "delete",
            host: Host::Queue,
            method: Method::DELETE,
            path: "/{account}/{queue}",
            operation: Some("Queue_Delete"),
        },
        Route {
            id: "send",
            host: Host::Queue,
            method: Method::POST,
            path: "/{account}/{queue}/messages",
            operation: Some("Queue_SendMessage"),
        },
        Route {
            id: "receive",
            host: Host::Queue,
            method: Method::GET,
            path: "/{account}/{queue}/messages",
            operation: Some("Queue_ReceiveMessages"),
        },
        Route {
            id: "peek",
            host: Host::Queue,
            method: Method::GET,
            path: "/{account}/{queue}/messages",
            operation: Some("Queue_PeekMessages"),
        },
        Route {
            id: "clear",
            host: Host::Queue,
            method: Method::DELETE,
            path: "/{account}/{queue}/messages",
            operation: Some("Queue_Clear"),
        },
        Route {
            id: "update",
            host: Host::Queue,
            method: Method::PUT,
            path: "/{account}/{queue}/messages/{message}",
            operation: Some("Queue_UpdateMessage"),
        },
        Route {
            id: "remove",
            host: Host::Queue,
            method: Method::DELETE,
            path: "/{account}/{queue}/messages/{message}",
            operation: Some("Queue_DeleteMessage"),
        },
    ]
}

pub(super) struct Queues {
    clock: ServiceClock,
    accounts: Accounts,
    /// Each account's queues, keyed by the account name, a slash, and the queue name.
    store: Store<Queue>,
}

#[derive(Clone)]
struct Queue {
    metadata: Metadata,
    randomness: Randomness,
    messages: Vec<Message>,
}

#[derive(Clone)]
struct Message {
    id: String,
    text: String,
    receipt: String,
    inserted: SystemTime,
    /// `None` for a message that never expires.
    expires: Option<Deadline>,
    visible: Deadline,
    dequeues: u64,
}

#[derive(Clone, Copy)]
struct Deadline {
    at: SystemTime,
    since: u64,
}

impl Deadline {
    fn new(clock: &Progress, seconds: u64) -> Option<Self> {
        let at = clock.now().checked_add(Duration::from_secs(seconds))?;
        (at.duration_since(UNIX_EPOCH).ok()? <= LAST_HTTP_DATE).then(|| Self {
            at,
            since: clock.version(),
        })
    }

    fn passed(self, clock: &Progress) -> bool {
        clock.reached(self.at, self.since)
    }
}

impl Queues {
    pub(super) fn new(clock: ServiceClock, accounts: Accounts) -> Self {
        Self {
            clock,
            accounts,
            store: Store::new(),
        }
    }

    pub(super) fn handle(&self, call: &Call<'_>) -> Response {
        let Some(query) = wire::query(call.request) else {
            return invalid_input();
        };
        let component = query.get("comp").map(String::as_str);
        let action = match (call.route, component) {
            ("list" | "list-slash", Some("list")) => "list",
            ("create", Some("metadata")) => "set-metadata",
            ("properties", Some("metadata")) => "properties",
            ("receive", None) if query.get("peekonly").is_some_and(|peek| peek == "true") => "peek",
            (
                action @ ("create" | "delete" | "send" | "receive" | "clear" | "update" | "remove"),
                None,
            ) => action,
            _ => return not_modeled(call.request),
        };
        let account = parameter(call, "account");
        let clock = self.clock.progress();
        let verdict = if self.accounts.verifies(call.request, &account, &query) {
            Verdict::Accepted(Principal::verified(account.clone(), None))
        } else {
            Verdict::Refused(Refusal {
                response: error(
                    StatusCode::FORBIDDEN,
                    "AuthenticationFailed",
                    "Server failed to authenticate the request. Make sure the Authorization header is formed correctly.",
                ),
                stage: Stage::Authentication,
                accept_all: None,
            })
        };
        if let Decision::Deny { response, .. } = call.gate.decide(Ask {
            plane: Plane::Data,
            host: Host::Queue,
            request: call.request,
            action,
            scope: call.request.uri().path(),
            verdict,
        }) {
            return response;
        }

        let parameters: &[&str] = match action {
            "list" => &["comp", "prefix"],
            "set-metadata" | "properties" => &["comp"],
            "send" => &["messagettl", "visibilitytimeout"],
            "receive" => &["numofmessages", "visibilitytimeout"],
            "peek" => &["numofmessages", "peekonly"],
            "update" => &["popreceipt", "visibilitytimeout"],
            "remove" => &["popreceipt"],
            _ => &[],
        };
        if wire::header(call.request.headers(), "x-ms-version") != API_VERSION {
            return error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                &format!("Azure Double emulates Queue Storage only at x-ms-version {API_VERSION}."),
            );
        }
        if query
            .keys()
            .any(|name| !parameters.contains(&name.as_str()))
        {
            return not_modeled(call.request);
        }
        if action == "list" {
            return self.list(&account, &query);
        }
        let name = parameter(call, "queue");
        if !valid_name(&name) {
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidResourceName",
                "The queue name is invalid.",
            );
        }
        self.queue(call, &format!("{account}/{name}"), action, &query, &clock)
    }

    fn queue(
        &self,
        call: &Call<'_>,
        name: &str,
        action: &str,
        query: &Query,
        clock: &Progress,
    ) -> Response {
        match action {
            "create" => self.create(name, call),
            "delete" => match self.store.delete(name, Precondition::Exists) {
                Ok(_) => empty(StatusCode::NO_CONTENT),
                Err(_) => queue_missing(),
            },
            "properties" => self
                .store
                .get(name)
                .map_or_else(queue_missing, |queue| queue.value.properties(clock)),
            "set-metadata" => match wire::metadata(call.request.headers()) {
                Some(metadata) => self.change(name, |queue| {
                    queue.metadata.clone_from(&metadata);
                    Ok(empty(StatusCode::NO_CONTENT))
                }),
                None => invalid_input(),
            },
            "peek" => self
                .store
                .get(name)
                .map_or_else(queue_missing, |queue| peek(&queue.value, query, clock)),
            "send" => self.change(name, |queue| queue.send(call, query, clock)),
            "receive" => self.change(name, |queue| queue.receive(query, clock)),
            "clear" => self.change(name, |queue| {
                queue.messages.clear();
                Ok(empty(StatusCode::NO_CONTENT))
            }),
            "update" | "remove" => {
                let id = parameter(call, "message");
                self.change(name, |queue| {
                    queue.change_message(call, action, &id, query, clock)
                })
            }
            _ => not_modeled(call.request),
        }
    }

    fn create(&self, name: &str, call: &Call<'_>) -> Response {
        let Some(metadata) = wire::metadata(call.request.headers()) else {
            return invalid_input();
        };
        loop {
            if let Some(existing) = self.store.get(name) {
                return if existing.value.metadata == metadata {
                    empty(StatusCode::NO_CONTENT)
                } else {
                    error(
                        StatusCode::CONFLICT,
                        "QueueAlreadyExists",
                        "The queue already exists.",
                    )
                };
            }
            let queue = Queue {
                metadata: metadata.clone(),
                randomness: Randomness::new(),
                messages: Vec::new(),
            };
            if self.store.put(name, queue, Precondition::Absent).is_ok() {
                return empty(StatusCode::CREATED);
            }
        }
    }

    fn list(&self, account: &str, query: &Query) -> Response {
        let prefix = query.get("prefix").map_or("", String::as_str);
        let scope = format!("{account}/");
        let mut body = "<EnumerationResults>".to_owned();
        if !prefix.is_empty() {
            element(&mut body, "Prefix", prefix);
        }
        body.push_str("<Queues>");
        for (name, _) in self
            .store
            .snapshot()
            .iter()
            .filter_map(|(key, queue)| Some((key.strip_prefix(&scope)?, queue)))
            .filter(|(name, _)| name.starts_with(prefix))
        {
            body.push_str("<Queue>");
            element(&mut body, "Name", name);
            body.push_str("</Queue>");
        }
        body.push_str("</Queues><NextMarker /></EnumerationResults>");
        xml(StatusCode::OK, body)
    }

    fn change(
        &self,
        name: &str,
        edit: impl Fn(&mut Queue) -> Result<Response, Response>,
    ) -> Response {
        loop {
            let Some(current) = self.store.get(name) else {
                return queue_missing();
            };
            let mut queue = current.value.as_ref().clone();
            match edit(&mut queue) {
                Err(response) => return response,
                Ok(response) => {
                    if self
                        .store
                        .put(name, queue, Precondition::Matches(current.version))
                        .is_ok()
                    {
                        return response;
                    }
                }
            }
        }
    }
}

impl Queue {
    fn properties(&self, clock: &Progress) -> Response {
        let mut response = empty(StatusCode::OK);
        for (name, value) in &self.metadata {
            let name = azure_double_provider::http::HeaderName::from_bytes(
                format!("x-ms-meta-{name}").as_bytes(),
            )
            .expect("metadata names were validated");
            response.headers_mut().insert(name, value.clone());
        }
        let count = self
            .messages
            .iter()
            .filter(|message| !message.expired(clock))
            .count();
        set_header(
            &mut response,
            "x-ms-approximate-messages-count",
            &count.to_string(),
        );
        response
    }

    fn send(
        &mut self,
        call: &Call<'_>,
        query: &Query,
        clock: &Progress,
    ) -> Result<Response, Response> {
        let text = message_text(call.request.body())?;
        // `-1` asks for a message that never expires.
        let ttl = match query.get("messagettl").map(String::as_str) {
            Some("-1") => None,
            _ => Some(number(
                query,
                "messagettl",
                WEEK,
                1..=LAST_HTTP_DATE.as_secs(),
            )?),
        };
        let delay = number(query, "visibilitytimeout", 0, 0..=WEEK)?;
        if ttl.is_some_and(|ttl| delay >= ttl) {
            return Err(invalid_input());
        }
        let message = Message {
            id: self.randomness.next_guid().to_string(),
            text,
            receipt: receipt()?,
            inserted: clock.now(),
            expires: match ttl {
                Some(ttl) => Some(Deadline::new(clock, ttl).ok_or_else(invalid_input)?),
                None => None,
            },
            visible: Deadline::new(clock, delay).ok_or_else(invalid_input)?,
            dequeues: 0,
        };
        let mut body = "<QueueMessagesList>".to_owned();
        message.write(&mut body, MessageShape::Sent);
        body.push_str("</QueueMessagesList>");
        self.messages.retain(|message| !message.expired(clock));
        self.messages.push(message);
        Ok(xml(StatusCode::CREATED, body))
    }

    fn receive(&mut self, query: &Query, clock: &Progress) -> Result<Response, Response> {
        let count = batch(query)?;
        let seconds = number(query, "visibilitytimeout", 30, 1..=WEEK)?;
        let visible = Deadline::new(clock, seconds).ok_or_else(invalid_input)?;
        self.messages.retain(|message| !message.expired(clock));
        let mut body = "<QueueMessagesList>".to_owned();
        for message in self
            .messages
            .iter_mut()
            .filter(|message| message.visible.passed(clock))
            .take(count)
        {
            message.receipt = receipt()?;
            message.visible = visible;
            message.dequeues += 1;
            message.write(&mut body, MessageShape::Received);
        }
        body.push_str("</QueueMessagesList>");
        Ok(xml(StatusCode::OK, body))
    }

    fn change_message(
        &mut self,
        call: &Call<'_>,
        action: &str,
        id: &str,
        query: &Query,
        clock: &Progress,
    ) -> Result<Response, Response> {
        // A stale receipt names no message, so it gets the same answer as an unknown ID.
        let missing = || {
            error(
                StatusCode::NOT_FOUND,
                "MessageNotFound",
                "The specified message does not exist.",
            )
        };
        let index = self
            .messages
            .iter()
            .position(|message| message.id == id && !message.expired(clock))
            .ok_or_else(missing)?;
        let provided = query.get("popreceipt").ok_or_else(invalid_input)?;
        let message = &mut self.messages[index];
        if *provided != message.receipt {
            return Err(missing());
        }
        let mut response = empty(StatusCode::NO_CONTENT);
        if action == "remove" {
            self.messages.remove(index);
        } else {
            if !query.contains_key("visibilitytimeout") {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "MissingRequiredQueryParameter",
                    "A required query parameter was not specified for this request: visibilitytimeout.",
                ));
            }
            let seconds = number(query, "visibilitytimeout", 0, 0..=WEEK)?;
            let visible = Deadline::new(clock, seconds).ok_or_else(invalid_input)?;
            if message
                .expires
                .is_some_and(|expires| visible.at >= expires.at)
            {
                return Err(invalid_input());
            }
            let body = call.request.body();
            if !body.is_empty() {
                message.text = message_text(body)?;
            }
            message.visible = visible;
            message.receipt = receipt()?;
            set_header(&mut response, "x-ms-popreceipt", &message.receipt);
            set_header(
                &mut response,
                "x-ms-time-next-visible",
                &httpdate::fmt_http_date(visible.at),
            );
        }
        Ok(response)
    }
}

#[derive(Clone, Copy)]
enum MessageShape {
    Sent,
    Received,
    Peeked,
}

impl Message {
    fn expired(&self, clock: &Progress) -> bool {
        self.expires.is_some_and(|expires| expires.passed(clock))
    }

    fn write(&self, body: &mut String, shape: MessageShape) {
        body.push_str("<QueueMessage>");
        element(body, "MessageId", &self.id);
        element(
            body,
            "InsertionTime",
            &httpdate::fmt_http_date(self.inserted),
        );
        element(
            body,
            "ExpirationTime",
            // Azure reports the last HTTP date for a message that never expires.
            &httpdate::fmt_http_date(
                self.expires
                    .map_or(UNIX_EPOCH + LAST_HTTP_DATE, |expires| expires.at),
            ),
        );
        if !matches!(shape, MessageShape::Peeked) {
            element(body, "PopReceipt", &self.receipt);
            element(
                body,
                "TimeNextVisible",
                &httpdate::fmt_http_date(self.visible.at),
            );
        }
        if !matches!(shape, MessageShape::Sent) {
            let _ = write!(body, "<DequeueCount>{}</DequeueCount>", self.dequeues);
            element(body, "MessageText", &self.text);
        }
        body.push_str("</QueueMessage>");
    }
}

fn peek(queue: &Queue, query: &Query, clock: &Progress) -> Response {
    let count = match batch(query) {
        Ok(count) => count,
        Err(response) => return response,
    };
    let mut body = "<QueueMessagesList>".to_owned();
    for message in queue
        .messages
        .iter()
        .filter(|message| !message.expired(clock) && message.visible.passed(clock))
        .take(count)
    {
        message.write(&mut body, MessageShape::Peeked);
    }
    body.push_str("</QueueMessagesList>");
    xml(StatusCode::OK, body)
}

fn batch(query: &Query) -> Result<usize, Response> {
    number(query, "numofmessages", 1, 1..=32)
        .map(|count| usize::try_from(count).expect("a batch of at most 32"))
}

fn number(
    query: &Query,
    name: &str,
    default: u64,
    range: std::ops::RangeInclusive<u64>,
) -> Result<u64, Response> {
    query.get(name).map_or(Ok(default), |value| {
        value
            .parse()
            .ok()
            .filter(|value| range.contains(value))
            .ok_or_else(invalid_input)
    })
}

fn parameter(call: &Call<'_>, name: &str) -> String {
    call.params
        .iter()
        .find(|(key, _)| *key == name)
        .map_or_else(String::new, |(_, value)| resources::decode(value))
}

fn valid_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn receipt() -> Result<String, Response> {
    secret::opaque()
        .map_err(|detail| error(StatusCode::INTERNAL_SERVER_ERROR, "InternalError", &detail))
}

fn queue_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "QueueNotFound",
        "The specified queue does not exist.",
    )
}

fn invalid_input() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "InvalidInput",
        "The Queue Storage request contains invalid input.",
    )
}

/// Reads a Put Message or Update Message body, refusing text over the 64 KiB that Azure
/// [documents](https://learn.microsoft.com/en-us/rest/api/storageservices/put-message).
fn message_text(body: &[u8]) -> Result<String, Response> {
    let text = wire::message_text(body).ok_or_else(invalid_input)?;
    if text.len() > MESSAGE_LIMIT {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "MessageTooLarge",
            "The message exceeds the maximum allowed size.",
        ));
    }
    Ok(text)
}

/// Names the operation by its method and path only, because query values such as a pop
/// receipt are secrets.
fn not_modeled(request: &Request) -> Response {
    error(
        StatusCode::NOT_IMPLEMENTED,
        "NotImplemented",
        &format!(
            "Azure Double doesn't emulate the Queue Storage request {} {}.",
            request.method(),
            request.uri().path()
        ),
    )
}
