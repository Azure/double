//! Fault rules: test controls that make Azure Double answer chosen requests with an error, or hold
//! them for a set time before they reach the routes, so a test can check how a client copes.
//!
//! A rule names a listener by its host, such as `graph` or `resourceManager`, and a path on it.
//! The next requests that match get the rule's answer before any provider route runs, as many as
//! the rule's count, and then requests reach the routes again. The answer has:
//!
//! - the rule's status, or `429 Too Many Requests` when it names none;
//! - the rule's JSON body, or the error body Microsoft documents for that status on that host;
//! - a `Retry-After` header when the rule sets one, and the rule's other headers.
//!
//! Microsoft documents one such body that Azure Double answers with: Microsoft Graph's throttling
//! error, from the sample response in its throttling guidance
//! (<https://learn.microsoft.com/en-us/graph/throttling#sample-response>). For any other status or
//! host, a rule names its own body, and a rule that can't answer with a documented body is
//! refused.
//!
//! A rule that names a latency, from 1 to 60000 milliseconds, never answers. It holds each
//! matching request for that long and then lets it reach the routes, which answer as they always
//! do, as many requests as its count. It names no part of an answer, so a rule is either an error
//! rule or a latency rule. The wait is real time on the host, not service time, so a test that
//! stops the service clock still sees requests slow down. Requests it holds at the same time wait
//! side by side: the server waits without blocking its listeners, and a write that a provider
//! dispatches through Resource Manager waits on the thread that dispatched it. When a latency rule
//! and an error rule both match a request, the request waits, and then gets the error if the
//! error rule still matches it and has a count left.
//!
//! A rule matches the host of the listener a request arrives on, not how it arrives, so it answers
//! on a plain HTTP listener and an HTTPS listener alike. A rule for `resourceManager` also matches
//! each request a provider dispatches through Resource Manager in-process, through
//! `call.resource_manager`.
//!
//! [`Faults`] is a provider like any other: an executable opts into it with
//! [`Faults::declaration`], and only then does it serve the `azure-double fault`
//! commands, the `/api/management/faults` routes, and the portal form. It declares no HTTP
//! routes of its own; instead it answers a matching request through
//! [`Provider::intercept`](azure_double_provider::Provider::intercept), and names the time to hold
//! one through [`Provider::delay`](azure_double_provider::Provider::delay), before the server tries
//! any provider's routes.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::{Clock, Randomness, ServiceClock, SystemClock};
use azure_double_guid::Guid;
use azure_double_provider::http::header::{
    AUTHORIZATION, HeaderMap, HeaderName, HeaderValue, RETRY_AFTER,
};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration};
use azure_double_provider::{
    Bytes, Call, Field, Host, Kind, MANAGEMENT_PREFIX, Manage, ManagementError, Operation, Output,
    Provider, Record, Reply, Response, Route,
};
use azure_double_state::{Precondition, PreconditionFailed, Store, Version};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_PAD_INDIFFERENT;
use serde_json::{Map, Value, json};

use crate::{
    management::{LISTENERS, Listeners},
    utc,
};

/// The longest a latency rule holds a request, in milliseconds: one minute, longer than the
/// timeouts tests usually set on a single request, and short enough that a mistyped rule can't
/// stall a test run for long.
const LATENCY_LIMIT_MS: u64 = 60_000;

const LIST: &str = "fault-list";
const SHOW: &str = "fault-show";
const SET: &str = "fault-set";
const DELETE: &str = "fault-delete";

/// The methods a rule can be limited to.
const METHODS: [Method; 7] = [
    Method::GET,
    Method::HEAD,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
    Method::OPTIONS,
];

/// The headers a rule can't set, because the server sets them for each connection and body.
const SERVER_HEADERS: [&str; 7] = [
    "connection",
    "content-length",
    "keep-alive",
    "proxy-connection",
    "te",
    "transfer-encoding",
    "upgrade",
];

const NAME: Field = Field {
    name: "name",
    kind: Kind::Text,
    required: true,
    summary: "The rule's name: 1 to 63 letters, digits, and hyphens.",
};

const HOST: Field = Field {
    name: "host",
    kind: Kind::Text,
    required: false,
    summary: "The listener whose requests the rule matches, using its endpoint name from azure-double start. Without it, graph.",
};

const METHOD: Field = Field {
    name: "method",
    kind: Kind::Text,
    required: false,
    summary: "The HTTP method the rule matches: GET, HEAD, POST, PUT, PATCH, DELETE, or OPTIONS. Without it, the rule matches every method.",
};

const PATH: Field = Field {
    name: "path",
    kind: Kind::Text,
    required: true,
    summary: "The request path the rule matches, such as /v1.0/users/*/memberOf. A * segment matches any one segment, letter case doesn't matter, and the query string is ignored.",
};

const PRINCIPAL: Field = Field {
    name: "principal",
    kind: Kind::Text,
    required: false,
    summary: "The object ID of the only caller the rule matches, compared with the oid claim of the request's bearer token. Without it, the rule matches every caller.",
};

const STATUS: Field = Field {
    name: "status",
    kind: Kind::Integer,
    required: false,
    summary: "The HTTP status code an error rule answers with, from 400 to 599. An error rule without it answers 429 Too Many Requests.",
};

const BODY: Field = Field {
    name: "body",
    kind: Kind::Document,
    required: false,
    summary: "The JSON object an error rule answers with. An error rule without it answers with the error body Microsoft documents for the status on the host, which exists only for Microsoft Graph's 429.",
};

const HEADER: Field = Field {
    name: "header",
    kind: Kind::Pairs,
    required: false,
    summary: "Headers the answer carries, each a name with a text value, such as x-ms-ratelimit-remaining-subscription-reads with 0. Every answer has Content-Type application/json unless a header here replaces it. Retry-After has its own field, retryAfter (--retry-after).",
};

const COUNT: Field = Field {
    name: "count",
    kind: Kind::Integer,
    required: true,
    summary: "How many matching requests the rule answers or holds.",
};

const REMAINING: Field = Field {
    name: "remaining",
    kind: Kind::Integer,
    required: true,
    summary: "How many more matching requests the rule answers or holds.",
};

const RETRY_AFTER_SECONDS: Field = Field {
    name: "retryAfter",
    kind: Kind::Integer,
    required: false,
    summary: "The number of seconds the answer's Retry-After header asks the client to wait. Without it, the answer has no Retry-After header.",
};

const LATENCY: Field = Field {
    name: "latencyMs",
    kind: Kind::Integer,
    required: false,
    summary: "How long, from 1 to 60000 milliseconds, the rule holds each matching request before it reaches the routes, which answer as usual. A rule with a latency never answers, so it names no status, body, header, or retryAfter.",
};

const RULE: &[Field] = &[
    NAME,
    HOST,
    METHOD,
    PATH,
    PRINCIPAL,
    STATUS,
    BODY,
    HEADER,
    LATENCY,
    COUNT,
    REMAINING,
    RETRY_AFTER_SECONDS,
];

/// The fault rules of one instance, which start empty. An executable that wants fault rules
/// registers one in its `providers()`, like any other provider.
#[derive(Debug)]
pub struct Faults {
    rules: Store<Rule>,
    clock: ServiceClock,
    initial_randomness: Randomness,
    randomness: Store<Randomness>,
    /// The listeners a rule can name.
    listeners: Listeners,
}

impl Default for Faults {
    fn default() -> Self {
        Self::new(SystemClock::new(), Clock::default(), Randomness::new())
    }
}

/// One rule, as `azure-double fault set` stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    /// The host of the listener whose requests the rule answers.
    host: Host,
    /// The method the rule answers, or `None` for every method.
    method: Option<Method>,
    /// The path pattern, as the caller wrote it.
    path: String,
    /// The object ID of the only caller the rule answers, or `None` for every caller.
    principal: Option<String>,
    /// The status the rule names, or `None` for `429 Too Many Requests`.
    status: Option<StatusCode>,
    /// The body the rule names, or `None` for the documented body.
    body: Option<Map<String, Value>>,
    /// The headers the answer carries besides `Content-Type` and `Retry-After`.
    header: Vec<(HeaderName, HeaderValue)>,
    /// How long the rule holds a request, or `None` for a rule that answers with an error.
    latency: Option<Duration>,
    count: u64,
    remaining: u64,
    retry_after: Option<u64>,
}

impl Rule {
    fn matches(&self, host: Host, method: &Method, path: &str, caller: Option<&str>) -> bool {
        self.host == host
            && self.method.as_ref().is_none_or(|own| own == method)
            && path_matches(&self.path, path)
            && self.principal.as_deref().is_none_or(|principal| {
                caller.is_some_and(|caller| caller.eq_ignore_ascii_case(principal))
            })
    }

    /// The status the rule answers with.
    fn status(&self) -> StatusCode {
        self.status.unwrap_or(StatusCode::TOO_MANY_REQUESTS)
    }

    /// The response the rule answers a request with at the time `now`.
    fn answer(&self, now: SystemTime, next_request_id: impl FnOnce() -> Guid) -> Response {
        let body = match &self.body {
            Some(body) => Value::Object(body.clone()),
            // A rule without a body names a status with a documented one, which today is only
            // Microsoft Graph's throttling error.
            None => graph_throttling(now, next_request_id()),
        };
        let mut response = azure_double_provider::response::json(self.status(), &body);
        let headers = response.headers_mut();
        if let Some(seconds) = self.retry_after {
            headers.insert(RETRY_AFTER, HeaderValue::from(seconds));
        }
        for (name, value) in &self.header {
            headers.insert(name.clone(), value.clone());
        }
        response
    }
}

impl Faults {
    /// Registers the fault rules as a platform service in the executables that install it.
    #[must_use]
    pub fn declaration() -> Declaration {
        Declaration::new("faults", "The instance's fault rules.", |handles| {
            let clock = handles.require(&CLOCK)?;
            let mut faults = Self::with_service_clock(clock, Randomness::new());
            faults.listeners = handles.require(&LISTENERS)?;
            Ok(Built::new().provider(Box::new(faults)))
        })
        .listed("Fault rules", Category::Other)
        .needs(&CLOCK)
        .needs(&LISTENERS)
        .management(&["faults"])
        .core()
    }

    /// Creates an empty provider with the instance's clock and identifier source.
    ///
    /// `host` shares the monotonic origin used to configure `clock`. Each response with the
    /// built-in Graph body advances `randomness` once.
    #[must_use]
    pub fn new(host: SystemClock, clock: Clock, randomness: Randomness) -> Self {
        Self::with_service_clock(ServiceClock::with_initial(host, clock), randomness)
    }

    /// Creates empty fault rules sharing the instance service clock.
    #[must_use]
    pub fn with_service_clock(clock: ServiceClock, randomness: Randomness) -> Self {
        Self {
            rules: Store::new(),
            clock,
            initial_randomness: randomness,
            randomness: Store::new(),
            listeners: Listeners::default(),
        }
    }

    /// Answers a request that arrived on the listener for `host` when an error rule with a
    /// remaining count matches it, and counts the answer against that rule. Rules are tried in
    /// name order. Returns the rule's name with its answer, or `None` when no rule answers, so the
    /// request goes on to the provider routes.
    pub(crate) fn throttle(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<(String, Response)> {
        let rules = self.rules.snapshot();
        if rules.is_empty() {
            return None;
        }
        let caller = caller(headers);
        rules.iter().find_map(|(name, _)| {
            let rule = self.take(name, false, host, method, path, caller.as_deref())?;
            let now = self.clock.now();
            Some((
                name.to_string(),
                rule.answer(now, || self.next_request_id()),
            ))
        })
    }

    /// How long to hold a request for `host` when a latency rule with a remaining count matches
    /// it, which counts the request against that rule. Rules are tried in name order.
    fn hold(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Duration> {
        let rules = self.rules.snapshot();
        if rules.is_empty() {
            return None;
        }
        let caller = caller(headers);
        rules.iter().find_map(|(name, _)| {
            self.take(name, true, host, method, path, caller.as_deref())?
                .latency
        })
    }

    /// Advances the instance's sequence with the same compare-and-swap used for rule counts.
    fn next_request_id(&self) -> Guid {
        const KEY: &str = "request-id";
        loop {
            let (mut next, condition) = match self.randomness.get(KEY) {
                Some(entry) => (
                    entry.value.as_ref().clone(),
                    Precondition::Matches(entry.version),
                ),
                None => (self.initial_randomness.clone(), Precondition::Absent),
            };
            let id = next.next_guid();
            if self.randomness.put(KEY, next, condition).is_ok() {
                return id;
            }
        }
    }

    /// Takes one answer from the rule `name` if it matches and is a latency rule exactly when
    /// `latency` is set, and returns the rule as it was.
    ///
    /// The count goes down with a compare-and-swap at the version read, so two requests that race
    /// for the last answer can't both get it. The loser reads the rule again.
    fn take(
        &self,
        name: &str,
        latency: bool,
        host: Host,
        method: &Method,
        path: &str,
        caller: Option<&str>,
    ) -> Option<Arc<Rule>> {
        loop {
            let entry = self.rules.get(name)?;
            let rule = &*entry.value;
            if rule.remaining == 0
                || rule.latency.is_some() != latency
                || !rule.matches(host, method, path, caller)
            {
                return None;
            }
            let next = Rule {
                remaining: rule.remaining - 1,
                ..rule.clone()
            };
            if self
                .rules
                .put(name, next, Precondition::Matches(entry.version))
                .is_ok()
            {
                return Some(entry.value);
            }
        }
    }
}

/// Response metadata for request logging. It is not sent on the wire.
#[derive(Clone)]
pub(crate) struct FaultName(pub(crate) String);

impl Provider for Faults {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// Fault rules declare no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    /// Answers a request that an error rule matches with the rule's error before the server tries
    /// any provider's routes.
    fn intercept(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Response> {
        let (name, mut response) = self.throttle(host, method, path, headers)?;
        response.extensions_mut().insert(FaultName(name));
        Some(response)
    }

    /// Holds a request that a latency rule matches for the rule's latency, before the server
    /// asks the interceptors and tries the routes.
    fn delay(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Duration> {
        self.hold(host, method, path, headers)
    }

    fn management(&self) -> Vec<Operation> {
        vec![
            Operation {
                id: LIST,
                summary: "List the fault rules.",
                noun: "fault",
                verb: "list",
                method: Method::GET,
                path: "/faults",
                input: &[],
                output: Output::List(RULE),
            },
            Operation {
                id: SHOW,
                summary: "Show one fault rule and how many more requests it answers or holds.",
                noun: "fault",
                verb: "show",
                method: Method::GET,
                path: "/faults/{name}",
                input: &[NAME],
                output: Output::Item(RULE),
            },
            Operation {
                id: SET,
                summary: "Answer the next requests on a path with an error, or hold them for a latency, or change such a rule at the version you read.",
                noun: "fault",
                verb: "set",
                method: Method::PUT,
                path: "/faults/{name}",
                input: &[
                    NAME,
                    HOST,
                    METHOD,
                    PATH,
                    PRINCIPAL,
                    STATUS,
                    BODY,
                    HEADER,
                    LATENCY,
                    COUNT,
                    RETRY_AFTER_SECONDS,
                ],
                output: Output::Item(RULE),
            },
            Operation {
                id: DELETE,
                summary: "Delete a fault rule at the version you read.",
                noun: "fault",
                verb: "delete",
                method: Method::DELETE,
                path: "/faults/{name}",
                input: &[NAME],
                output: Output::Nothing,
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == LIST {
            let records = self
                .rules
                .snapshot()
                .iter()
                .map(|(name, rule)| record(name, &rule.value, rule.version))
                .collect();
            return Ok(Reply::List(records));
        }
        let name = call.text(NAME.name).unwrap_or_default();
        check_name(name)?;
        match call.operation {
            SHOW => self
                .rules
                .get(name)
                .map(|rule| Reply::Item(record(name, &rule.value, rule.version)))
                .ok_or_else(|| missing(name)),
            SET => {
                let rule = rule(name, call, &self.listeners)?;
                // Without If-Match, a set only creates, so it can't overwrite a change it never
                // saw.
                let precondition = call.if_match.map_or(Precondition::Absent, |version| {
                    Precondition::Matches(Version::new(version))
                });
                let version = self
                    .rules
                    .put(name, rule.clone(), precondition)
                    .map_err(|failed| stale(name, call.if_match, failed))?;
                Ok(Reply::Item(record(name, &rule, version)))
            }
            // DELETE, the only other operation.
            _ => {
                let Some(version) = call.if_match else {
                    let current = self.rules.get(name).ok_or_else(|| missing(name))?;
                    return Err(ManagementError::stale(
                        &target(name),
                        None,
                        Some(current.version.get()),
                    ));
                };
                self.rules
                    .delete(name, Precondition::Matches(Version::new(version)))
                    .map_err(|failed| stale(name, call.if_match, failed))?;
                Ok(Reply::Nothing)
            }
        }
    }
}

/// Reads and checks the rule a `fault set` call describes.
fn rule(name: &str, call: &Manage<'_>, listeners: &Listeners) -> Result<Rule, ManagementError> {
    let host = match call.text(HOST.name) {
        None => Host::Graph,
        Some(host) => listeners.find(host).ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "A rule can't answer the host '{host}'. Name a listener as azure-double start names its endpoint: {}. Without --host, a rule answers graph.",
                listeners.names()
            ))
        })?,
    };
    let path = call.text(PATH.name).unwrap_or_default();
    check_path(host, path)?;
    let method = call
        .text(METHOD.name)
        .map(|method| {
            let upper = method.to_ascii_uppercase();
            METHODS
                .iter()
                .find(|known| known.as_str() == upper)
                .cloned()
                .ok_or_else(|| {
                    ManagementError::invalid_input(format!(
                        "A rule can't answer the method '{method}'. Use GET, HEAD, POST, PUT, PATCH, DELETE, or OPTIONS, or leave out --method to answer every method."
                    ))
                })
        })
        .transpose()?;
    let principal = call.text(PRINCIPAL.name).map(str::to_owned);
    if principal.as_deref().is_some_and(str::is_empty) {
        return Err(ManagementError::invalid_input(
            "The principal is empty. Send the object ID of the caller the rule matches, or leave out --principal to match every caller.",
        ));
    }
    let count = call
        .integer(COUNT.name)
        .and_then(|count| u64::try_from(count).ok())
        .filter(|count| *count > 0)
        .ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "A rule needs a count of 1 or more. To stop the rule from answering, delete it with 'azure-double fault delete --name {name} --if-match <etag>'."
            ))
        })?;
    let latency = latency(call)?;
    if latency.is_some() {
        return Ok(Rule {
            host,
            method,
            path: path.to_owned(),
            principal,
            status: None,
            body: None,
            header: Vec::new(),
            latency,
            count,
            remaining: count,
            retry_after: None,
        });
    }
    let status = match call.integer(STATUS.name) {
        None => None,
        Some(code) => Some(error_status(code).ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "A rule answers with an error, so its status must be from 400 to 599, such as --status 503, not {code}."
            ))
        })?),
    };
    let body = call.document(BODY.name).cloned();
    let answers = status.unwrap_or(StatusCode::TOO_MANY_REQUESTS);
    if body.is_none() && !is_documented(host, answers) {
        return Err(ManagementError::invalid_input(format!(
            "Azure Double knows no error body that Microsoft documents for status {} on {}. Give the JSON object to answer with in --body.",
            answers.as_u16(),
            host.name()
        )));
    }
    let header = headers(call)?;
    let retry_after = match call.integer(RETRY_AFTER_SECONDS.name) {
        None => None,
        Some(seconds) => Some(u64::try_from(seconds).ok().ok_or_else(|| {
            ManagementError::invalid_input(
                "Retry-After must be 0 or more seconds, such as --retry-after 1.",
            )
        })?),
    };
    Ok(Rule {
        host,
        method,
        path: path.to_owned(),
        principal,
        status,
        body,
        header,
        latency: None,
        count,
        remaining: count,
        retry_after,
    })
}

/// Reads a `fault set` call's latency, and checks that the call names no part of an answer with
/// it, because a latency rule never answers.
fn latency(call: &Manage<'_>) -> Result<Option<Duration>, ManagementError> {
    let Some(milliseconds) = call.integer(LATENCY.name) else {
        return Ok(None);
    };
    let milliseconds = u64::try_from(milliseconds)
        .ok()
        .filter(|milliseconds| (1..=LATENCY_LIMIT_MS).contains(milliseconds))
        .ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "--latency-ms must be from 1 to {LATENCY_LIMIT_MS} milliseconds, such as --latency-ms 500, not {milliseconds}."
            ))
        })?;
    let named = [
        (STATUS.name, "--status"),
        (BODY.name, "--body"),
        (HEADER.name, "--header"),
        (RETRY_AFTER_SECONDS.name, "--retry-after"),
    ]
    .into_iter()
    .find(|(field, _)| call.input.contains_key(*field));
    if let Some((_, option)) = named {
        return Err(ManagementError::invalid_input(format!(
            "A rule either holds requests for a latency or answers them with an error, so it can't name --latency-ms with {option}. Leave out {option} to hold the requests and let the routes answer, or leave out --latency-ms to answer with an error."
        )));
    }
    Ok(Some(Duration::from_millis(milliseconds)))
}

/// The status for `code` when it's an error status, from 400 to 599.
fn error_status(code: i64) -> Option<StatusCode> {
    u16::try_from(code)
        .ok()
        .filter(|code| (400..=599).contains(code))
        .and_then(|code| StatusCode::from_u16(code).ok())
}

/// Whether Microsoft documents an error body for `status` on `host` that Azure Double answers
/// with when a rule names none. Microsoft Graph's throttling guidance has the only one
/// (<https://learn.microsoft.com/en-us/graph/throttling#sample-response>). Microsoft publishes
/// statuses without bodies for the others that clients retry, such as IMDS's 410 and Key Vault's
/// 429, so a rule for those names its own body.
fn is_documented(host: Host, status: StatusCode) -> bool {
    host == Host::Graph && status == StatusCode::TOO_MANY_REQUESTS
}

/// Reads and checks the headers a `fault set` call names, in name order.
fn headers(call: &Manage<'_>) -> Result<Vec<(HeaderName, HeaderValue)>, ManagementError> {
    let mut headers: Vec<(HeaderName, HeaderValue)> = Vec::new();
    for (given, value) in call.pairs(HEADER.name).unwrap_or_default() {
        let Ok(name) = HeaderName::from_bytes(given.as_bytes()) else {
            return Err(ManagementError::invalid_input(format!(
                "'{given}' isn't a header name. A header name has letters, digits, and the characters !#$%&'*+-.^_`|~, such as x-ms-ratelimit-remaining-subscription-reads."
            )));
        };
        if name == RETRY_AFTER {
            return Err(ManagementError::invalid_input(
                "Set Retry-After with --retry-after, which takes a number of seconds, instead of --header.",
            ));
        }
        if SERVER_HEADERS.contains(&name.as_str()) {
            return Err(ManagementError::invalid_input(format!(
                "A rule can't set the header {given}, because the server sets it for each connection and body. Leave it out."
            )));
        }
        if headers.iter().any(|(named, _)| *named == name) {
            return Err(ManagementError::invalid_input(format!(
                "The header {name} is named twice. Header names ignore letter case, so name each header once."
            )));
        }
        let Ok(value) = HeaderValue::from_str(value) else {
            return Err(ManagementError::invalid_input(format!(
                "The value of the header {given} isn't a header value. It can have visible ASCII characters, spaces, and tabs, but not line breaks or other control characters."
            )));
        };
        headers.push((name, value));
    }
    Ok(headers)
}

/// Checks a rule's path pattern for the listener of `host`.
fn check_path(host: Host, path: &str) -> Result<(), ManagementError> {
    if !path.starts_with('/') {
        return Err(ManagementError::invalid_input(format!(
            "The path '{path}' must start with '/', such as /v1.0/users or /v1.0/users/*/memberOf."
        )));
    }
    if path.contains(['?', '#']) {
        return Err(ManagementError::invalid_input(format!(
            "The path '{path}' has a query string. A rule matches the path and ignores the query, so leave out everything from '?' on."
        )));
    }
    if let Some(segment) = path
        .split('/')
        .find(|segment| segment.contains('*') && *segment != "*")
    {
        return Err(ManagementError::invalid_input(format!(
            "The path segment '{segment}' mixes '*' with other characters. A '*' stands for one whole path segment, as in /v1.0/users/*/memberOf."
        )));
    }
    let lower = path.to_ascii_lowercase();
    let management = lower
        .strip_prefix(MANAGEMENT_PREFIX)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    if host == Host::Portal && management {
        return Err(ManagementError::invalid_input(format!(
            "The path '{path}' is on the management API, which fault rules never answer, so that a rule can always be changed or deleted. Use a path outside {MANAGEMENT_PREFIX}."
        )));
    }
    Ok(())
}

/// Reports whether `path` matches `pattern`: segment by segment, ignoring ASCII letter case, with
/// a `*` segment matching any one non-empty segment.
fn path_matches(pattern: &str, path: &str) -> bool {
    let mut pattern = pattern.split('/');
    let mut path = path.split('/');
    loop {
        match (pattern.next(), path.next()) {
            (None, None) => return true,
            (Some("*"), Some(segment)) if !segment.is_empty() => {}
            (Some(expected), Some(segment)) if expected.eq_ignore_ascii_case(segment) => {}
            _ => return false,
        }
    }
}

/// The `oid` claim of the request's bearer token: the object ID of the user or service principal
/// that calls. The signature isn't checked, because a rule only chooses which response to fake.
fn caller(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let payload = token.trim().split('.').nth(1)?;
    let claims: Value =
        serde_json::from_slice(&URL_SAFE_PAD_INDIFFERENT.decode(payload).ok()?).ok()?;
    claims.get("oid")?.as_str().map(str::to_owned)
}

/// The throttling error from Microsoft Graph's sample response, with `request_id` and the
/// time `now`.
fn graph_throttling(now: SystemTime, request_id: Guid) -> Value {
    json!({
        "error": {
            "code": "TooManyRequests",
            "innerError": {
                "code": "429",
                "date": date(now),
                "message": "Please retry after",
                "request-id": request_id.to_string(),
                "status": "429",
            },
            "message": "Please retry again later.",
        }
    })
}

/// Writes `time` in UTC the way the sample's `innerError.date` does, such as
/// `2020-08-18T12:51:51`.
fn date(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (year, month, day) = utc::civil(seconds / 86_400);
    let rest = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// The rule `name` as management operations return it. Each optional field appears only when the
/// rule names it, as it was sent, except that the host, the method, and the header names take
/// their usual spelling: `keyVault`, `POST`, and lowercase header names.
fn record(name: &str, rule: &Rule, version: Version) -> Record {
    let mut fields = Map::new();
    fields.insert(NAME.name.to_owned(), Value::from(name));
    fields.insert(HOST.name.to_owned(), Value::from(rule.host.name()));
    if let Some(method) = &rule.method {
        fields.insert(METHOD.name.to_owned(), Value::from(method.as_str()));
    }
    fields.insert(PATH.name.to_owned(), Value::from(rule.path.as_str()));
    if let Some(principal) = &rule.principal {
        fields.insert(PRINCIPAL.name.to_owned(), Value::from(principal.as_str()));
    }
    if let Some(status) = rule.status {
        fields.insert(STATUS.name.to_owned(), Value::from(status.as_u16()));
    }
    if let Some(body) = &rule.body {
        fields.insert(BODY.name.to_owned(), Value::Object(body.clone()));
    }
    if !rule.header.is_empty() {
        let header = rule
            .header
            .iter()
            .map(|(name, value)| {
                let value = value.to_str().unwrap_or_default();
                (name.as_str().to_owned(), Value::from(value))
            })
            .collect();
        fields.insert(HEADER.name.to_owned(), Value::Object(header));
    }
    if let Some(latency) = rule.latency {
        let milliseconds = u64::try_from(latency.as_millis()).unwrap_or(LATENCY_LIMIT_MS);
        fields.insert(LATENCY.name.to_owned(), Value::from(milliseconds));
    }
    fields.insert(COUNT.name.to_owned(), Value::from(rule.count));
    fields.insert(REMAINING.name.to_owned(), Value::from(rule.remaining));
    if let Some(seconds) = rule.retry_after {
        fields.insert(RETRY_AFTER_SECONDS.name.to_owned(), Value::from(seconds));
    }
    Record {
        fields,
        version: Some(version.get()),
    }
}

fn check_name(name: &str) -> Result<(), ManagementError> {
    let valid = (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err(ManagementError::invalid_input(format!(
            "Fault rule name '{name}' isn't valid. Use 1 to 63 letters, digits, and hyphens, such as 'users-throttled'."
        )))
    }
}

fn target(name: &str) -> String {
    format!("Fault rule '{name}'")
}

fn missing(name: &str) -> ManagementError {
    ManagementError::not_found(format!(
        "Fault rule '{name}' doesn't exist. Run 'azure-double fault list' to see the rules, or create it with 'azure-double fault set --name {name} --path <path> --count <n>'."
    ))
}

fn stale(name: &str, sent: Option<u64>, failed: PreconditionFailed) -> ManagementError {
    ManagementError::stale(&target(name), sent, failed.current.map(Version::get))
}

#[cfg(test)]
mod tests {
    use azure_double_ambient::HostTime;
    use base64::engine::general_purpose;

    use super::*;

    #[test]
    fn patterns_match_whole_segments_without_regard_to_case() {
        for (pattern, path, expected) in [
            ("/v1.0/users", "/v1.0/users", true),
            ("/v1.0/users", "/V1.0/Users", true),
            ("/v1.0/users", "/v1.0/users/", false),
            ("/v1.0/users", "/v1.0/users/abc", false),
            ("/v1.0/users/*/memberOf", "/v1.0/users/abc/memberOf", true),
            ("/v1.0/users/*/memberOf", "/v1.0/users//memberOf", false),
            ("/v1.0/users/*/memberOf", "/v1.0/users/a/b/memberOf", false),
            ("/*", "/v1.0", true),
            ("/*", "/v1.0/users", false),
        ] {
            assert_eq!(path_matches(pattern, path), expected, "{pattern} {path}");
        }
    }

    #[test]
    fn dates_are_utc_without_a_fraction_or_zone() {
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00"),
            (1_597_755_111, "2020-08-18T12:51:51"),
            (951_868_799, "2000-02-29T23:59:59"),
            (1_797_046_200, "2026-12-12T03:30:00"),
        ] {
            let time = UNIX_EPOCH + Duration::from_secs(seconds);
            assert_eq!(date(time), expected, "{seconds}");
        }
    }

    #[test]
    fn the_caller_is_the_bearer_token_oid() {
        let mut headers = HeaderMap::new();
        assert_eq!(caller(&headers), None);
        let claims = r#"{"oid":"abc","tid":"t"}"#;
        let payload = general_purpose::URL_SAFE_NO_PAD.encode(claims);
        let padded = general_purpose::URL_SAFE.encode(claims);
        assert_ne!(payload, padded);
        for value in [
            format!("Bearer h.{payload}.s"),
            format!("bearer h.{payload}"),
            format!("Bearer h.{padded}.s"),
        ] {
            headers.insert(AUTHORIZATION, HeaderValue::from_str(&value).expect("ASCII"));
            assert_eq!(caller(&headers).as_deref(), Some("abc"), "{value}");
        }
        for value in [
            format!("Basic h.{payload}.s"),
            "Bearer opaque".to_owned(),
            "Bearer h.!!!.s".to_owned(),
        ] {
            headers.insert(AUTHORIZATION, HeaderValue::from_str(&value).expect("ASCII"));
            assert_eq!(caller(&headers), None, "{value}");
        }
    }

    #[test]
    fn supplied_clock_dates_each_throttle() {
        let host = HostTime {
            system: UNIX_EPOCH,
            monotonic: Duration::ZERO,
        };
        let mut clock = Clock::default();
        clock.stop(host);
        clock.set(UNIX_EPOCH + Duration::from_secs(1_597_755_111), host);
        let faults = Faults::new(SystemClock::new(), clock, Randomness::from_seed(42));
        set_rule(&faults, 2);

        for _ in 0..2 {
            assert_eq!(throttle_error(&faults)["date"], "2020-08-18T12:51:51");
        }
    }

    #[test]
    fn supplied_seed_reproduces_request_ids() {
        for _ in 0..2 {
            let mut randomness = Randomness::from_seed(0);
            randomness.set_seed(1_234_567);
            let faults = Faults::new(SystemClock::new(), Clock::default(), randomness);
            set_rule(&faults, 3);

            for id in [
                "599ed017-fb08-4c85-ac73-f08458540fa5",
                "883ebce5-a3f2-4c77-bfbe-f740e9177b3f",
                "e3b83467-08cb-4ecd-ac4f-7dbc989944f6",
            ] {
                assert_eq!(throttle_error(&faults)["request-id"], id);
            }
        }
    }

    fn throttle_error(faults: &Faults) -> Value {
        let response = faults
            .intercept(Host::Graph, &Method::GET, "/v1.0/me", &HeaderMap::new())
            .expect("the rule answers");
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        let body: Value = serde_json::from_slice(response.body()).expect("Graph error body");
        body["error"]["innerError"].clone()
    }

    fn set_rule(faults: &Faults, count: u64) {
        let input = Map::from_iter([
            ("name".to_owned(), json!("one")),
            ("path".to_owned(), json!("/v1.0/me")),
            ("count".to_owned(), json!(count)),
            ("retryAfter".to_owned(), json!(2)),
        ]);
        faults
            .manage(&Manage {
                operation: SET,
                input: &input,
                if_match: None,
                origins: &azure_double_provider::Origins::default(),
            })
            .expect("the rule is created");
    }

    #[test]
    fn the_last_answer_goes_to_one_request() {
        let faults = Faults::default();
        set_rule(&faults, 1);
        let headers = HeaderMap::new();
        let portal = faults.throttle(Host::Portal, &Method::GET, "/v1.0/me", &headers);
        assert!(portal.is_none(), "a rule answers only its own host");
        let answers: Vec<Option<String>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        faults
                            .throttle(Host::Graph, &Method::GET, "/v1.0/me", &headers)
                            .map(|(name, _)| name)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("no panic"))
                .collect()
        });
        let answered: Vec<&String> = answers.iter().flatten().collect();
        assert_eq!(
            answered,
            ["one"],
            "one request gets the answer, with the rule's name"
        );
    }

    #[test]
    fn only_error_statuses_are_accepted() {
        for (code, expected) in [
            (399, None),
            (400, Some(StatusCode::BAD_REQUEST)),
            (410, Some(StatusCode::GONE)),
            (
                599,
                Some(StatusCode::from_u16(599).expect("599 is a status code")),
            ),
            (600, None),
            (-429, None),
            (65_965, None),
        ] {
            assert_eq!(error_status(code), expected, "{code}");
        }
    }
}
