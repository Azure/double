//! The Queue Storage operations selected from the pinned Queue Storage REST specification.

use std::fmt::Write as _;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::{Progress, Randomness, ServiceClock};
use azure_double_provider::http::StatusCode;
use azure_double_provider::{Call, Host, Request, Response, resources, routes, secret};
use azure_double_state::{Precondition, Store};

use super::accounts::Accounts;
use super::wire::{self, Metadata, Query, element, empty, error, set_header, valid_name, xml};

const WEEK: u64 = 7 * 24 * 60 * 60;
const LAST_HTTP_DATE: Duration = Duration::from_secs(253_402_300_799);
/// The service versions that released clients send: `Azure.Storage.Queues` 12.28.2 sends
/// `2026-10-06`, and `@azure/storage-queue` 12.32.0 sends `2026-04-06`.
pub(super) const API_VERSIONS: [&str; 2] = ["2026-04-06", "2026-10-06"];
/// The largest message text, in UTF-8 bytes, that Put Message and Update Message accept.
const MESSAGE_LIMIT: usize = 64 * 1024;

routes! {
    /// A request for an account's queues, for one queue, or for its messages. A route is a method
    /// and a path. Where the query selects the operation, as `comp=metadata` does, one variant
    /// answers several operations, and [`operation`] tells them apart.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum QueueRoute<'a> on Queue {
        #[route(GET, "/{account}", operation = "Service_GetQueues")]
        List { account } = "list",
        #[route(GET, "/{account}/")]
        ListSlash { account } = "list-slash",
        #[route(PUT, "/{account}/{queue}", operation = "Queue_Create")]
        #[route(PUT, "/{account}/{queue}", operation = "Queue_SetMetadata")]
        Create { account, queue } = "create",
        #[route(GET, "/{account}/{queue}", operation = "Queue_GetProperties")]
        Properties { account, queue } = "properties",
        #[route(DELETE, "/{account}/{queue}", operation = "Queue_Delete")]
        Delete { account, queue } = "delete",
        #[route(POST, "/{account}/{queue}/messages", operation = "Queue_SendMessage")]
        Send { account, queue } = "send",
        #[route(GET, "/{account}/{queue}/messages", operation = "Queue_ReceiveMessages")]
        #[route(GET, "/{account}/{queue}/messages", operation = "Queue_PeekMessages")]
        Receive { account, queue } = "receive",
        #[route(DELETE, "/{account}/{queue}/messages", operation = "Queue_Clear")]
        Clear { account, queue } = "clear",
        #[route(PUT, "/{account}/{queue}/messages/{message}", operation = "Queue_UpdateMessage")]
        Update { account, queue, message } = "update",
        #[route(DELETE, "/{account}/{queue}/messages/{message}", operation = "Queue_DeleteMessage")]
        Remove { account, queue, message } = "remove",
        // Azure Double emulates no POST operation on an account's own path. These two routes answer
        // a POST there, such as a user delegation key request, as not emulated instead of as a
        // method not allowed.
        #[route(POST, "/{account}")]
        ListPost { account } = "list-post",
        #[route(POST, "/{account}/")]
        ListPostSlash { account } = "list-post-slash",
    }
}

/// The action that `route` and `query` select and the query parameters it accepts besides
/// `timeout`, or `None` when Azure Double doesn't emulate the request.
fn operation(
    route: QueueRoute<'_>,
    query: &Query,
) -> Option<(&'static str, &'static [&'static str])> {
    let component = query.get("comp").map(String::as_str);
    let peek = query.get("peekonly").is_some_and(|peek| peek == "true");
    let (action, required, parameters): (_, _, &'static [&'static str]) = match route {
        QueueRoute::List { .. } | QueueRoute::ListSlash { .. } => {
            ("list", Some("list"), &["comp", "prefix"])
        }
        QueueRoute::Create { .. } if component == Some("metadata") => {
            ("set-metadata", component, &["comp"])
        }
        QueueRoute::Create { .. } => ("create", None, &[]),
        QueueRoute::Properties { .. } => ("properties", Some("metadata"), &["comp"]),
        QueueRoute::Delete { .. } => ("delete", None, &[]),
        QueueRoute::Send { .. } => ("send", None, &["messagettl", "visibilitytimeout"]),
        QueueRoute::Receive { .. } if peek => ("peek", None, &["numofmessages", "peekonly"]),
        QueueRoute::Receive { .. } => ("receive", None, &["numofmessages", "visibilitytimeout"]),
        QueueRoute::Clear { .. } => ("clear", None, &[]),
        QueueRoute::Update { .. } => ("update", None, &["popreceipt", "visibilitytimeout"]),
        QueueRoute::Remove { .. } => ("remove", None, &["popreceipt"]),
        QueueRoute::ListPost { .. } | QueueRoute::ListPostSlash { .. } => return None,
    };
    (component == required).then_some((action, parameters))
}

/// The account, the queue, and the message that `route` captured, percent-decoded. A part that the
/// route doesn't have is empty.
fn captured(route: QueueRoute<'_>) -> [String; 3] {
    let parts = match route {
        QueueRoute::List { account }
        | QueueRoute::ListSlash { account }
        | QueueRoute::ListPost { account }
        | QueueRoute::ListPostSlash { account } => [account, "", ""],
        QueueRoute::Create { account, queue }
        | QueueRoute::Properties { account, queue }
        | QueueRoute::Delete { account, queue }
        | QueueRoute::Send { account, queue }
        | QueueRoute::Receive { account, queue }
        | QueueRoute::Clear { account, queue } => [account, queue, ""],
        QueueRoute::Update {
            account,
            queue,
            message,
        }
        | QueueRoute::Remove {
            account,
            queue,
            message,
        } => [account, queue, message],
    };
    parts.map(resources::decode)
}

pub(super) struct Queues {
    clock: ServiceClock,
    accounts: Accounts,
}

pub(super) struct Contents {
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
        Self { clock, accounts }
    }

    pub(super) fn handle(&self, call: &Call<'_>, route: QueueRoute<'_>) -> Response {
        let Some(query) = wire::query(call.request) else {
            return invalid_input();
        };
        let Some((action, parameters)) = operation(route, &query) else {
            return not_modeled(call.request);
        };
        if wire::shared_access_signature(call.request, &query) {
            return not_modeled(call.request);
        }
        let [account, name, message] = captured(route);
        let clock = self.clock.progress();
        let incarnation = match self
            .accounts
            .authorize(call, Host::Queue, action, &account, &query)
        {
            Ok(incarnation) => incarnation,
            Err(refused) => return refused,
        };

        if !API_VERSIONS.contains(&wire::header(call.request.headers(), "x-ms-version")) {
            return error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                &format!(
                    "Azure Double emulates Queue Storage only at x-ms-version {}.",
                    API_VERSIONS.join(" or ")
                ),
            );
        }
        if query
            .keys()
            .any(|name| name != "timeout" && !parameters.contains(&name.as_str()))
            || !wire::modeled_timeout(&query)
        {
            return not_modeled(call.request);
        }
        if action == "list" {
            return incarnation.queues.list(&account, &query);
        }
        if !valid_name(&name) {
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidResourceName",
                "The queue name is invalid.",
            );
        }
        incarnation.queues.queue(
            call,
            &format!("{account}/{name}"),
            action,
            &message,
            &query,
            &clock,
        )
    }
}

impl Contents {
    pub(super) fn new() -> Self {
        Self {
            store: Store::new(),
        }
    }

    fn queue(
        &self,
        call: &Call<'_>,
        name: &str,
        action: &str,
        message: &str,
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
            "update" | "remove" => self.change(name, |queue| {
                queue.change_message(call, action, message, query, clock)
            }),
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
        wire::set_metadata(&mut response, &self.metadata);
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
    query
        .get(name)
        .map_or(Ok(default), |value| wire::integer(name, value, range))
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

fn not_modeled(request: &Request) -> Response {
    wire::not_modeled("Queue Storage", request)
}
