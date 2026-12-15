//! Fault rules: test controls that make Azure Double answer chosen requests with an error, so a
//! test can check how a client copes.
//!
//! Today a rule answers the next requests on a Microsoft Graph path with `429 Too Many Requests`,
//! the status Microsoft Graph sends when it throttles a client. The response carries the
//! `Retry-After` header the rule sets and the error from the sample response in Microsoft Graph's
//! throttling guidance (<https://learn.microsoft.com/en-us/graph/throttling#sample-response>).
//! A rule answers as many requests as its count, and then requests reach Microsoft Graph's routes
//! again.
//!
//! [`Faults`] is a provider like any other: an executable registers it in its `providers()` the
//! same way it registers any other provider, and only then does it serve the `azure-double fault`
//! commands, the `/api/management/faults` routes, and the portal form. It declares no HTTP
//! routes of its own; instead it answers a matching request through
//! [`Provider::intercept`](azure_double_provider::Provider::intercept), before the server tries
//! any provider's routes.

use std::time::{SystemTime, UNIX_EPOCH};

use azure_double_ambient::{Clock, Guid, Randomness, SystemClock};
use azure_double_provider::http::header::{
    AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, RETRY_AFTER,
};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Host, Kind, Manage, ManagementError, Operation, Output, Provider, Record,
    Reply, Response, Route,
};
use azure_double_state::{Precondition, PreconditionFailed, Store, Version};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_PAD_INDIFFERENT;
use serde_json::{Map, Value, json};

const LIST: &str = "fault-list";
const SHOW: &str = "fault-show";
const SET: &str = "fault-set";
const DELETE: &str = "fault-delete";

/// The only host a rule answers today, as the `host` field names it.
const GRAPH: &str = "graph";

/// The methods a rule can be limited to: the methods Microsoft Graph's REST API uses.
const METHODS: [Method; 5] = [
    Method::GET,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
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
    summary: "The service whose requests the rule answers. Only graph, for Microsoft Graph, is supported, and it's the default.",
};

const METHOD: Field = Field {
    name: "method",
    kind: Kind::Text,
    required: false,
    summary: "The HTTP method the rule answers: GET, POST, PUT, PATCH, or DELETE. Without it, the rule answers every method.",
};

const PATH: Field = Field {
    name: "path",
    kind: Kind::Text,
    required: true,
    summary: "The request path the rule answers, such as /v1.0/users/*/memberOf. A * segment matches any one segment, letter case doesn't matter, and the query string is ignored.",
};

const PRINCIPAL: Field = Field {
    name: "principal",
    kind: Kind::Text,
    required: false,
    summary: "The object ID of the only caller the rule answers, matched against the oid claim of the request's bearer token. Without it, the rule answers every caller.",
};

const COUNT: Field = Field {
    name: "count",
    kind: Kind::Integer,
    required: true,
    summary: "How many matching requests the rule answers with 429 Too Many Requests.",
};

const REMAINING: Field = Field {
    name: "remaining",
    kind: Kind::Integer,
    required: true,
    summary: "How many more matching requests the rule answers with 429 Too Many Requests.",
};

const RETRY_AFTER_SECONDS: Field = Field {
    name: "retryAfter",
    kind: Kind::Integer,
    required: true,
    summary: "The number of seconds the 429 response's Retry-After header asks the client to wait.",
};

const RULE: &[Field] = &[
    NAME,
    HOST,
    METHOD,
    PATH,
    PRINCIPAL,
    COUNT,
    REMAINING,
    RETRY_AFTER_SECONDS,
];

/// The fault rules of one instance, which start empty. An executable that wants fault rules
/// registers one in its `providers()`, like any other provider.
#[derive(Debug)]
pub struct Faults {
    rules: Store<Rule>,
    host: SystemClock,
    clock: Clock,
    initial_randomness: Randomness,
    randomness: Store<Randomness>,
}

impl Default for Faults {
    fn default() -> Self {
        Self::new(SystemClock::new(), Clock::default(), Randomness::new())
    }
}

/// One rule, as `azure-double fault set` stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    /// The method the rule answers, or `None` for every method.
    method: Option<Method>,
    /// The path pattern, as the caller wrote it.
    path: String,
    /// The object ID of the only caller the rule answers, or `None` for every caller.
    principal: Option<String>,
    count: u64,
    remaining: u64,
    retry_after: u64,
}

impl Rule {
    fn matches(&self, method: &Method, path: &str, caller: Option<&str>) -> bool {
        self.method.as_ref().is_none_or(|own| own == method)
            && path_matches(&self.path, path)
            && self.principal.as_deref().is_none_or(|principal| {
                caller.is_some_and(|caller| caller.eq_ignore_ascii_case(principal))
            })
    }
}

impl Faults {
    /// Creates an empty provider with the instance's clock and identifier source.
    ///
    /// `host` shares the monotonic origin used to configure `clock`. Each throttled response
    /// advances `randomness` once; requests the provider doesn't throttle leave it unchanged.
    #[must_use]
    pub fn new(host: SystemClock, clock: Clock, randomness: Randomness) -> Self {
        Self {
            rules: Store::new(),
            host,
            clock,
            initial_randomness: randomness,
            randomness: Store::new(),
        }
    }

    /// Answers a request with `429 Too Many Requests` when a rule with a remaining count matches
    /// it, and counts the answer against that rule. Rules are tried in name order. Returns `None`
    /// when no rule answers, so the request goes on to the provider routes.
    pub(crate) fn throttle(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Response> {
        if host != Host::Graph {
            return None;
        }
        let rules = self.rules.snapshot();
        if rules.is_empty() {
            return None;
        }
        let caller = caller(headers);
        rules
            .iter()
            .find_map(|(name, _)| self.take(name, method, path, caller.as_deref()))
            .map(|retry_after| {
                let now = self.clock.read(self.host.now()).instant;
                throttled(retry_after, now, self.next_request_id())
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

    /// Takes one answer from the rule `name` if it matches, and returns its `Retry-After`.
    ///
    /// The count goes down with a compare-and-swap at the version read, so two requests that race
    /// for the last answer can't both get it. The loser reads the rule again.
    fn take(&self, name: &str, method: &Method, path: &str, caller: Option<&str>) -> Option<u64> {
        loop {
            let entry = self.rules.get(name)?;
            let rule = &*entry.value;
            if rule.remaining == 0 || !rule.matches(method, path, caller) {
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
                return Some(rule.retry_after);
            }
        }
    }
}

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

    /// Answers a matching request with `429 Too Many Requests` before the server tries any
    /// provider's routes.
    fn intercept(
        &self,
        host: Host,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Response> {
        self.throttle(host, method, path, headers)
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
                summary: "Show one fault rule and how many more requests it answers.",
                noun: "fault",
                verb: "show",
                method: Method::GET,
                path: "/faults/{name}",
                input: &[NAME],
                output: Output::Item(RULE),
            },
            Operation {
                id: SET,
                summary: "Answer the next requests on a Microsoft Graph path with 429 Too Many Requests, or change such a rule at the version you read.",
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
                let rule = rule(name, call)?;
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
fn rule(name: &str, call: &Manage<'_>) -> Result<Rule, ManagementError> {
    let host = call.text(HOST.name).unwrap_or(GRAPH);
    if host != GRAPH {
        return Err(ManagementError::invalid_input(format!(
            "Fault rules answer Microsoft Graph requests only, so leave out --host or send --host graph, not '{host}'."
        )));
    }
    let path = call.text(PATH.name).unwrap_or_default();
    check_path(path)?;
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
                        "A rule can't answer the method '{method}'. Use GET, POST, PUT, PATCH, or DELETE, or leave out --method to answer every method."
                    ))
                })
        })
        .transpose()?;
    let principal = call.text(PRINCIPAL.name).map(str::to_owned);
    if principal.as_deref().is_some_and(str::is_empty) {
        return Err(ManagementError::invalid_input(
            "The principal is empty. Send the object ID of the caller the rule answers, or leave out --principal to answer every caller.",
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
    let retry_after = call
        .integer(RETRY_AFTER_SECONDS.name)
        .and_then(|seconds| u64::try_from(seconds).ok())
        .ok_or_else(|| {
            ManagementError::invalid_input(
                "Retry-After must be 0 or more seconds, such as --retry-after 1.",
            )
        })?;
    Ok(Rule {
        method,
        path: path.to_owned(),
        principal,
        count,
        remaining: count,
        retry_after,
    })
}

fn check_path(path: &str) -> Result<(), ManagementError> {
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

/// The throttling response from Microsoft Graph's sample, with this `Retry-After`, a new request
/// ID, and the time `now`.
fn throttled(retry_after: u64, now: SystemTime, request_id: Guid) -> Response {
    let body = json!({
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
    });
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(RETRY_AFTER, HeaderValue::from(retry_after));
    response
}

/// Writes `time` in UTC the way the sample's `innerError.date` does, such as
/// `2020-08-18T12:51:51`.
fn date(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (year, month, day) = civil(seconds / 86_400);
    let rest = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// The year, month, and day of the day `days` after 1970-01-01, in the proleptic Gregorian
/// calendar. This is the `civil_from_days` algorithm from Howard Hinnant's "chrono-Compatible
/// Low-Level Date Algorithms" (<https://howardhinnant.github.io/date_algorithms.html>), for days
/// on or after 1970-01-01.
fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

fn record(name: &str, rule: &Rule, version: Version) -> Record {
    let mut fields = Map::new();
    fields.insert(NAME.name.to_owned(), Value::from(name));
    fields.insert(HOST.name.to_owned(), Value::from(GRAPH));
    if let Some(method) = &rule.method {
        fields.insert(METHOD.name.to_owned(), Value::from(method.as_str()));
    }
    fields.insert(PATH.name.to_owned(), Value::from(rule.path.as_str()));
    if let Some(principal) = &rule.principal {
        fields.insert(PRINCIPAL.name.to_owned(), Value::from(principal.as_str()));
    }
    fields.insert(COUNT.name.to_owned(), Value::from(rule.count));
    fields.insert(REMAINING.name.to_owned(), Value::from(rule.remaining));
    fields.insert(
        RETRY_AFTER_SECONDS.name.to_owned(),
        Value::from(rule.retry_after),
    );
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
        "Fault rule '{name}' doesn't exist. Run 'azure-double fault list' to see the rules, or create it with 'azure-double fault set --name {name} --path <path> --count <n> --retry-after <seconds>'."
    ))
}

fn stale(name: &str, sent: Option<u64>, failed: PreconditionFailed) -> ManagementError {
    ManagementError::stale(&target(name), sent, failed.current.map(Version::get))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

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
            })
            .expect("the rule is created");
    }

    #[test]
    fn the_last_answer_goes_to_one_request() {
        let faults = Faults::default();
        set_rule(&faults, 1);
        let headers = HeaderMap::new();
        let answers: Vec<bool> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        faults
                            .throttle(Host::Graph, &Method::GET, "/v1.0/me", &headers)
                            .is_some()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("no panic"))
                .collect()
        });
        assert_eq!(answers.iter().filter(|answered| **answered).count(), 1);
        let portal = faults.throttle(Host::Portal, &Method::GET, "/v1.0/me", &headers);
        assert!(portal.is_none());
    }
}
