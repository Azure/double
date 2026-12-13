//! The request log: a record of each request a listener answers, so a person can see from the
//! server's side which requests arrived when a client fails.
//!
//! Every listener records each request it answers in a ring of the last [`RING_SIZE`] entries,
//! held in memory. An entry has the time the request arrived, the listener's host, the method,
//! the path, the query with every value but `api-version` replaced by `REDACTED`, the status, how
//! long the answer took, and what answered it. An entry never holds a header, a body, or any
//! other part of a request, so tokens and credentials never reach it. The one value taken from a
//! header is a GUID in the answer's `x-ms-correlation-request-id`, kept as a 128-bit number and
//! shown only by the monitor.
//!
//! `azure-double request list` and the `/api/management/requests` route list the ring, and the
//! management listing declares the operation for any generated page. `azure-double start
//! --request-log <path>` also appends each entry to a file as one line of JSON.
//!
//! A request whose connection ends before the server has a status for it, such as a client that
//! leaves while its request is in flight, is not an answered request. The log keeps it in a second
//! ring of its own, with the same size, that only the monitor reads: the listing, the API, and the
//! file hold answered requests alone, and a burst of aborted requests can't push an answered one
//! out. Both rings number their entries from one sequence.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwapOption;
use azure_double_ambient::HostTime;
use azure_double_monitor::{self as monitor, Capture};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Host, Kind, Manage, ManagementError, Operation, Output, Provider, Record,
    Reply, Response, Route,
};
use serde_json::{Map, Value, json};

use crate::faults::host_names;
use crate::utc;

/// How many entries each ring keeps by default, one for the requests that were answered and one
/// for those that weren't. A new entry replaces the oldest in its ring once the ring is full.
pub(crate) const RING_SIZE: usize = 1000;

/// The query parameter whose value an entry keeps.
const KEPT: &str = "api-version";

const LIST: &str = "request-list";

const HOST: Field = Field {
    name: "host",
    kind: Kind::Text,
    required: false,
    summary: "Only requests to this listener, named as azure-double start names its endpoint: portal, resourceManager, authority, graph, or keyVault.",
};

const STATUS: Field = Field {
    name: "status",
    kind: Kind::Integer,
    required: false,
    summary: "Only requests answered with this HTTP status code, such as 501.",
};

const SINCE: Field = Field {
    name: "since",
    kind: Kind::Text,
    required: false,
    summary: "Only requests that arrived at or after this UTC time, such as 2026-01-31T09:30:00Z or an entry's time.",
};

const LIMIT: Field = Field {
    name: "limit",
    kind: Kind::Integer,
    required: false,
    summary: "At most this many entries, the newest that match.",
};

const ENTRY: &[Field] = &[
    Field {
        name: "time",
        kind: Kind::Text,
        required: true,
        summary: "When the request arrived, in UTC to the millisecond.",
    },
    Field {
        name: "host",
        kind: Kind::Text,
        required: true,
        summary: "The listener the request arrived on, named as azure-double start names its endpoint.",
    },
    Field {
        name: "method",
        kind: Kind::Text,
        required: true,
        summary: "The request's HTTP method.",
    },
    Field {
        name: "path",
        kind: Kind::Text,
        required: true,
        summary: "The request's path.",
    },
    Field {
        name: "query",
        kind: Kind::Text,
        required: true,
        summary: "The request's query string, with every value but api-version shown as REDACTED, or empty.",
    },
    Field {
        name: "status",
        kind: Kind::Integer,
        required: true,
        summary: "The HTTP status code of the answer.",
    },
    Field {
        name: "durationMs",
        kind: Kind::Integer,
        required: true,
        summary: "How long the answer took, in milliseconds.",
    },
    Field {
        name: "answeredBy",
        kind: Kind::Text,
        required: true,
        summary: "What answered: route:<id> for a provider route, fault:<name> for a fault rule, management for the management API, portal for the portal itself, identity-header when the managed identity listener refuses an App Service request without its secret, metadata-header when it refuses an IMDS request without the Metadata: true header, unrouted when nothing serves the path, or misdirected when an HTTPS listener answered 421 Misdirected Request.",
    },
];

/// What answered a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answerer {
    /// The provider route with this ID.
    Route(&'static str),
    /// The fault rule with this name.
    Fault(String),
    /// The management API, under `/api/management` on the portal.
    Management,
    /// The portal's own pages and status.
    Portal,
    /// The managed identity listener's App Service secret check, which refused the request.
    IdentityHeader,
    /// The managed identity listener's IMDS `Metadata` header check, which refused the request.
    MetadataHeader,
    /// Nothing serves the path, or not with the request's method.
    Unrouted,
    /// The listener has no host by the name the request names, or the name differs from the TLS
    /// handshake's, so it answered 421 (Misdirected Request).
    Misdirected,
}

impl fmt::Display for Answerer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Route(id) => write!(f, "route:{id}"),
            Self::Fault(name) => write!(f, "fault:{name}"),
            Self::Management => f.write_str("management"),
            Self::Portal => f.write_str("portal"),
            Self::IdentityHeader => f.write_str("identity-header"),
            Self::MetadataHeader => f.write_str("metadata-header"),
            Self::Unrouted => f.write_str("unrouted"),
            Self::Misdirected => f.write_str("misdirected"),
        }
    }
}

/// A request as it arrived, before it's answered.
#[derive(Debug, Clone)]
pub(crate) struct Arrival {
    /// The host of the listener it arrived on.
    pub(crate) host: Host,
    pub(crate) method: Method,
    pub(crate) path: String,
    /// The raw query string, if any. [`Requests::record`] redacts it.
    pub(crate) query: Option<String>,
    /// The host's clocks when it arrived.
    pub(crate) at: HostTime,
}

/// One answered request.
#[derive(Debug)]
struct Entry {
    /// The order in which requests ended, starting at 0.
    sequence: u64,
    /// Milliseconds since the Unix epoch when the request arrived.
    time: u64,
    /// The service time when the request was answered, which the monitor shows.
    service_time: SystemTime,
    host: Host,
    method: Method,
    path: String,
    /// The redacted query.
    query: String,
    status: StatusCode,
    duration_ms: u64,
    answered_by: String,
    /// The GUID in the answer's correlation header, as a number, if it had one.
    correlation_id: Option<u128>,
}

impl Entry {
    fn fields(&self) -> Map<String, Value> {
        Map::from_iter([
            ("time".to_owned(), json!(utc::format_millis(self.time))),
            ("host".to_owned(), json!(self.host.name())),
            ("method".to_owned(), json!(self.method.as_str())),
            ("path".to_owned(), json!(self.path)),
            ("query".to_owned(), json!(self.query)),
            ("status".to_owned(), json!(self.status.as_u16())),
            ("durationMs".to_owned(), json!(self.duration_ms)),
            ("answeredBy".to_owned(), json!(self.answered_by)),
        ])
    }
}

/// One request whose connection ended before the server had a status for it. Nothing lists it but
/// the monitor, so it can't reach the request list, the API, or the file.
#[derive(Debug)]
struct Aborted {
    /// The order in which requests ended, from the same sequence as answered requests.
    sequence: u64,
    /// The service time when the connection ended.
    service_time: SystemTime,
    host: Host,
    method: Method,
    path: String,
}

/// An entry with a place in the order requests ended.
trait Numbered {
    fn sequence(&self) -> u64;
}

impl Numbered for Entry {
    fn sequence(&self) -> u64 {
        self.sequence
    }
}

impl Numbered for Aborted {
    fn sequence(&self) -> u64 {
        self.sequence
    }
}

/// How an answered request ended, beyond its status.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ending {
    /// The host's clocks when the answer was ready.
    pub(crate) done: HostTime,
    /// The service time then.
    pub(crate) service_time: SystemTime,
    /// The GUID in the answer's correlation header, as a number, if it had one.
    pub(crate) correlation_id: Option<u128>,
}

/// A ring of the last entries of one kind. Each new entry takes the next slot in turn and
/// replaces what the slot held, so the ring never grows.
#[derive(Debug)]
struct Lane<T> {
    slots: Box<[ArcSwapOption<T>]>,
    /// How many entries the lane has taken, which names the next slot.
    taken: AtomicU64,
}

impl<T: Numbered> Lane<T> {
    fn new(capacity: usize) -> Self {
        Self {
            slots: (0..capacity.max(1))
                .map(|_| ArcSwapOption::empty())
                .collect(),
            taken: AtomicU64::new(0),
        }
    }

    /// Puts `entry` in the next slot, keeping a newer entry that got there first.
    fn place(&self, entry: &Arc<T>) {
        let slot =
            &self.slots[slot_index(self.taken.fetch_add(1, Ordering::Relaxed), self.slots.len())];
        slot.rcu(|current| match current {
            Some(newer) if newer.sequence() > entry.sequence() => Some(Arc::clone(newer)),
            _ => Some(Arc::clone(entry)),
        });
    }

    /// The entries in the ring, in the order their requests ended.
    fn entries(&self) -> Vec<Arc<T>> {
        let mut entries: Vec<Arc<T>> = self
            .slots
            .iter()
            .filter_map(ArcSwapOption::load_full)
            .collect();
        entries.sort_by_key(|entry| entry.sequence());
        entries
    }
}

/// The request log of one instance.
///
/// Recording takes no lock. Each entry claims the next sequence number from a counter and swaps
/// itself into a slot of its ring, keeping a newer entry that got there first, so racing listeners
/// lose no entry while fewer than the ring's size are in flight.
///
/// An entry writes its file line right after it claims its number, with nothing between them that
/// yields. The server records every request on its one thread, so the file holds entries in the
/// order the ring lists them. A request that ended without a status writes no line.
#[derive(Debug)]
pub(crate) struct Requests {
    /// The requests the server answered with a status.
    answered: Lane<Entry>,
    /// The requests whose connection ended before the server had a status. They fill only this
    /// ring, so no number of them pushes an answered request out of the other.
    aborted: Lane<Aborted>,
    /// The next sequence number, shared by both rings.
    next: AtomicU64,
    /// The file `--request-log` names, if any.
    file: ArcSwapOption<File>,
}

impl Default for Requests {
    fn default() -> Self {
        Self::new(RING_SIZE)
    }
}

impl Requests {
    /// A log whose two rings each keep the last `capacity` entries, at least one, in memory
    /// only.
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            answered: Lane::new(capacity),
            aborted: Lane::new(capacity),
            next: AtomicU64::new(0),
            file: ArcSwapOption::empty(),
        }
    }

    /// Appends each entry recorded from now on to `file` as well, as one line of JSON.
    pub(crate) fn append_to(&self, file: File) {
        self.file.store(Some(Arc::new(file)));
    }

    /// Records a request that arrived as `arrival` and was answered with `status` by `by`, and
    /// ended as `ending` says.
    pub(crate) fn record(
        &self,
        arrival: Arrival,
        ending: Ending,
        status: StatusCode,
        by: &Answerer,
    ) {
        let time = arrival
            .at
            .system
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        let duration_ms = u64::try_from(
            ending
                .done
                .monotonic
                .saturating_sub(arrival.at.monotonic)
                .as_millis(),
        )
        .unwrap_or(u64::MAX);
        let sequence = self.next.fetch_add(1, Ordering::Relaxed);
        let entry = Arc::new(Entry {
            sequence,
            time,
            service_time: ending.service_time,
            host: arrival.host,
            method: arrival.method,
            path: arrival.path,
            query: arrival.query.as_deref().map(redact).unwrap_or_default(),
            status,
            duration_ms,
            answered_by: by.to_string(),
            correlation_id: ending.correlation_id,
        });
        if let Some(file) = self.file.load().as_deref() {
            self.append(file, &entry);
        }
        self.answered.place(&entry);
    }

    /// Records a request that arrived as `arrival` and whose connection ended at the service time
    /// `at`, before the server had a status for it.
    ///
    /// It allocates one entry and takes no lock. It reads no clock, writes no file, and calls
    /// nothing else, so it is safe to call as a request's future is dropped.
    pub(crate) fn record_aborted(&self, arrival: Arrival, at: SystemTime) {
        let sequence = self.next.fetch_add(1, Ordering::Relaxed);
        self.aborted.place(&Arc::new(Aborted {
            sequence,
            service_time: at,
            host: arrival.host,
            method: arrival.method,
            path: arrival.path,
        }));
    }

    /// Writes `entry` to `file` as one line of JSON. The first write that fails detaches the file
    /// and warns once; the ring goes on recording.
    fn append(&self, mut file: &File, entry: &Entry) {
        let mut line = Value::Object(entry.fields()).to_string();
        line.push('\n');
        if let Err(error) = file.write_all(line.as_bytes())
            && self.file.swap(None).is_some()
        {
            // Nothing else can report the failure: the request was answered already.
            let _ = writeln!(
                io::stderr(),
                "warning: the request log file can't be written, so it stops recording here; the API still lists requests: {error}"
            );
        }
    }

    fn list(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let host = call
            .text(HOST.name)
            .map(|name| {
                Host::from_name(name).ok_or_else(|| {
                    ManagementError::invalid_input(format!(
                        "There's no listener named '{name}' for host. Name one as azure-double start names its endpoint: {}.",
                        host_names()
                    ))
                })
            })
            .transpose()?;
        let status = call
            .integer(STATUS.name)
            .map(|status| {
                u16::try_from(status)
                    .ok()
                    .filter(|status| (100..=599).contains(status))
                    .ok_or_else(|| {
                        ManagementError::invalid_input(format!(
                            "The status {status} isn't an HTTP status code. Send one from 100 to 599, such as 501."
                        ))
                    })
            })
            .transpose()?;
        let since = call
            .text(SINCE.name)
            .map(|since| {
                utc::parse_millis(since).ok_or_else(|| {
                    ManagementError::invalid_input(format!(
                        "The since time '{since}' isn't a UTC time. Send one like 2026-01-31T09:30:00Z, or an entry's time."
                    ))
                })
            })
            .transpose()?;
        let limit = call
            .integer(LIMIT.name)
            .map(|limit| {
                usize::try_from(limit)
                    .ok()
                    .filter(|limit| *limit > 0)
                    .ok_or_else(|| {
                        ManagementError::invalid_input(format!(
                            "The limit {limit} is too small. Send 1 or more, or leave out limit to list every entry."
                        ))
                    })
            })
            .transpose()?;
        let mut entries: Vec<Arc<Entry>> = self
            .answered
            .entries()
            .into_iter()
            .filter(|entry| host.is_none_or(|host| entry.host == host))
            .filter(|entry| status.is_none_or(|status| entry.status.as_u16() == status))
            .filter(|entry| since.is_none_or(|since| entry.time >= since))
            .collect();
        if let Some(limit) = limit {
            entries.drain(..entries.len().saturating_sub(limit));
        }
        Ok(Reply::List(
            entries
                .iter()
                .map(|entry| Record {
                    fields: entry.fields(),
                    version: None,
                })
                .collect(),
        ))
    }
}

/// The slot that the entry with `sequence` takes in a ring of `capacity` slots.
fn slot_index(sequence: u64, capacity: usize) -> usize {
    // The remainder is below `capacity`, so it fits in a usize.
    usize::try_from(sequence % capacity as u64).unwrap_or_default()
}

/// Opens the file `--request-log` names, to append to it. A file this creates can be read and
/// written only by its owner where the system supports that, which is on Unix. An existing file
/// keeps its permissions, and on Windows a new file takes those of its folder.
pub(crate) fn open_file(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt as _;

    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path)
}

/// Returns `query` with the value of every parameter but `api-version` replaced by `REDACTED`,
/// and empty parameters left out.
///
/// Only a plain name and value keep the name: a name of up to [`NAME_LIMIT`] letters, digits,
/// `_`, `$`, `.`, or `-`, followed by `=` and a value. Anything else, such as a bare token, a name
/// with no value, base64 padding, or a percent-encoded name, becomes `REDACTED` whole. `api-version` keeps its value only when the
/// value looks like a version: up to [`NAME_LIMIT`] letters, digits, `.`, or `-`.
pub(crate) fn redact(query: &str) -> String {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((name, value))
                if plain(name, b"_$.-") && !value.is_empty() && !value.starts_with('=') =>
            {
                if name.eq_ignore_ascii_case(KEPT) && plain(value, b".-") {
                    pair.to_owned()
                } else {
                    format!("{name}=REDACTED")
                }
            }
            _ => REDACTED.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// The longest parameter name, or `api-version` value, that the log keeps.
const NAME_LIMIT: usize = 32;

/// What the log writes in place of a value or a parameter it doesn't keep.
const REDACTED: &str = "REDACTED";

/// Whether `text` is 1 to [`NAME_LIMIT`] ASCII letters, digits, and bytes from `extra`.
fn plain(text: &str, extra: &[u8]) -> bool {
    (1..=NAME_LIMIT).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || extra.contains(&byte))
}

/// The header whose value ties an answer to the rest of one operation.
pub(crate) const CORRELATION_ID: &str = "x-ms-correlation-request-id";

/// The number a GUID names, when `text` is a GUID: 32 hexadecimal digits in groups of 8, 4, 4, 4,
/// and 12, separated by hyphens. Any other text is `None`, so the log keeps no part of it.
pub(crate) fn guid(text: &str) -> Option<u128> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    let mut number = 0_u128;
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 8 | 13 | 18 | 23) {
            if *byte != b'-' {
                return None;
            }
        } else {
            number = (number << 4) | u128::from(char::from(*byte).to_digit(16)?);
        }
    }
    Some(number)
}

impl Provider for Requests {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// The request log declares no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        vec![Operation {
            id: LIST,
            summary: "List the requests the listeners answered, oldest first, with what answered each.",
            noun: "request",
            verb: "list",
            method: Method::GET,
            path: "/requests",
            input: &[HOST, STATUS, SINCE, LIMIT],
            output: Output::List(ENTRY),
        }]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        self.list(call)
    }
}

impl Capture for Requests {
    /// The answered and the aborted requests as the monitor reads them, oldest first. The
    /// monitor numbers requests from 1, so each sequence is the log's plus one.
    fn entries(&self) -> Vec<monitor::Entry> {
        let answered = self.answered.entries().into_iter().map(|entry| {
            let seen = monitor::Entry::new(
                entry.sequence + 1,
                entry.service_time,
                entry.host,
                entry.method.as_str(),
                &entry.path,
                monitor::Outcome::Status(entry.status),
            )
            .answered(&entry.answered_by, Duration::from_millis(entry.duration_ms));
            match entry.correlation_id {
                Some(id) => seen.correlated(id),
                None => seen,
            }
        });
        let aborted = self.aborted.entries().into_iter().map(|entry| {
            monitor::Entry::new(
                entry.sequence + 1,
                entry.service_time,
                entry.host,
                entry.method.as_str(),
                &entry.path,
                monitor::Outcome::Aborted,
            )
        });
        let mut entries: Vec<monitor::Entry> = answered.chain(aborted).collect();
        entries.sort_by_key(monitor::Entry::sequence);
        entries
    }
}

#[cfg(test)]
mod tests {
    use azure_double_provider::Origins;

    use super::*;

    fn at(millis: u64) -> HostTime {
        HostTime {
            system: SystemTime::UNIX_EPOCH + Duration::from_millis(millis),
            monotonic: Duration::from_millis(millis),
        }
    }

    fn arrival(path: &str, millis: u64) -> Arrival {
        Arrival {
            host: Host::Graph,
            method: Method::GET,
            path: path.to_owned(),
            query: None,
            at: at(millis),
        }
    }

    /// An ending at `done`, on the same service time as the host's, with no correlation ID.
    fn ending(done: HostTime) -> Ending {
        Ending {
            done,
            service_time: done.system,
            correlation_id: None,
        }
    }

    /// What the monitor reads: each request's sequence, path, and status, oldest first.
    fn seen(requests: &Requests) -> Vec<(u64, String, Option<u16>)> {
        Capture::entries(requests)
            .iter()
            .map(|entry| {
                (
                    entry.sequence(),
                    entry.path().to_owned(),
                    entry.status().map(|status| status.as_u16()),
                )
            })
            .collect()
    }

    fn answer(requests: &Requests, path: &str) {
        requests.record(
            arrival(path, 0),
            ending(at(0)),
            StatusCode::OK,
            &Answerer::Unrouted,
        );
    }

    fn abort(requests: &Requests, path: &str) {
        requests.record_aborted(arrival(path, 0), SystemTime::UNIX_EPOCH);
    }

    fn list(requests: &Requests, input: &Map<String, Value>) -> Vec<Map<String, Value>> {
        match requests.manage(&Manage {
            operation: LIST,
            input,
            if_match: None,
            origins: &Origins::default(),
        }) {
            Ok(Reply::List(records)) => records.into_iter().map(|record| record.fields).collect(),
            other => panic!("a list: {other:?}"),
        }
    }

    #[test]
    fn redaction_keeps_only_api_version() {
        assert_eq!(redact(""), "");
        assert_eq!(redact("api-version=2023-07-01"), "api-version=2023-07-01");
        assert_eq!(
            redact("api-version=1&client_secret=s3cret&&flag&API-VERSION=2&empty="),
            "api-version=1&client_secret=REDACTED&REDACTED&API-VERSION=2&REDACTED"
        );
        assert_eq!(redact("code=a=b"), "code=REDACTED");
        // Text that isn't a plain name and value is redacted whole: a bare token, base64 padding,
        // an encoded name, a long name, and an api-version that carries more than a version.
        assert_eq!(redact("eyJhbGciOi.eyJzdWIi.c2ln"), "REDACTED");
        assert_eq!(redact("dGhpc2lzYXNlY3JldA=="), "REDACTED");
        assert_eq!(redact("dGhpc2lzc2VjcmV0MTI="), "REDACTED");
        assert_eq!(redact("code%3Dabc123"), "REDACTED");
        assert_eq!(redact("c%6Fde=abc"), "REDACTED");
        assert_eq!(redact(&format!("{}=1", "a".repeat(33))), "REDACTED");
        assert_eq!(
            redact("api-version=2021-04-01;client_secret=s3cret"),
            "api-version=REDACTED"
        );
        assert_eq!(
            redact("$select=displayName&api-version=7.4-preview.1"),
            "$select=REDACTED&api-version=7.4-preview.1"
        );
    }

    #[test]
    fn the_ring_keeps_the_newest_entries() {
        let requests = Requests::new(3);
        for index in 0..5 {
            requests.record(
                arrival(&format!("/{index}"), index),
                ending(at(index + 7)),
                StatusCode::NOT_FOUND,
                &Answerer::Unrouted,
            );
        }
        let entries = list(&requests, &Map::new());
        let paths: Vec<&Value> = entries.iter().map(|entry| &entry["path"]).collect();
        assert_eq!(paths, ["/2", "/3", "/4"]);
        assert_eq!(entries[0]["durationMs"], 7);
        assert_eq!(entries[0]["time"], "1970-01-01T00:00:00.002Z");
        assert_eq!(entries[0]["answeredBy"], "unrouted");
    }

    #[test]
    fn racing_threads_below_the_bound_lose_no_entry() {
        let requests = Requests::new(400);
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let requests = &requests;
                scope.spawn(move || {
                    for index in 0..50 {
                        requests.record(
                            arrival(&format!("/{thread}/{index}"), 0),
                            ending(at(0)),
                            StatusCode::OK,
                            &Answerer::Route("example"),
                        );
                    }
                });
            }
        });
        let entries = list(&requests, &Map::new());
        assert_eq!(entries.len(), 400);
        let mut paths: Vec<&str> = entries
            .iter()
            .map(|entry| entry["path"].as_str().unwrap_or_default())
            .collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), 400);
    }

    #[test]
    fn an_aborted_request_is_not_in_the_request_list() {
        let requests = Requests::new(3);
        answer(&requests, "/answered");

        abort(&requests, "/aborted");

        let entries = list(&requests, &Map::new());
        let paths: Vec<&Value> = entries.iter().map(|entry| &entry["path"]).collect();
        assert_eq!(paths, ["/answered"]);
        assert_eq!(
            seen(&requests),
            [
                (1, "/answered".to_owned(), Some(200)),
                (2, "/aborted".to_owned(), None)
            ]
        );
    }

    #[test]
    fn a_burst_of_aborted_requests_pushes_out_no_answered_request() {
        let requests = Requests::new(3);
        for index in 0..3 {
            answer(&requests, &format!("/answered/{index}"));
        }

        for index in 0..10 {
            abort(&requests, &format!("/aborted/{index}"));
        }

        let entries = list(&requests, &Map::new());
        let paths: Vec<&Value> = entries.iter().map(|entry| &entry["path"]).collect();
        assert_eq!(paths, ["/answered/0", "/answered/1", "/answered/2"]);
        let aborted: Vec<String> = seen(&requests)
            .into_iter()
            .filter_map(|(_, path, status)| status.is_none().then_some(path))
            .collect();
        assert_eq!(
            aborted,
            ["/aborted/7", "/aborted/8", "/aborted/9"],
            "a full ring of aborted requests drops its own oldest"
        );
    }

    #[test]
    fn a_full_ring_of_answered_requests_drops_only_its_own_oldest() {
        let requests = Requests::new(2);

        answer(&requests, "/a0");
        abort(&requests, "/x1");
        answer(&requests, "/a2");
        abort(&requests, "/x3");
        answer(&requests, "/a4");

        assert_eq!(
            seen(&requests),
            [
                (2, "/x1".to_owned(), None),
                (3, "/a2".to_owned(), Some(200)),
                (4, "/x3".to_owned(), None),
                (5, "/a4".to_owned(), Some(200)),
            ],
            "one sequence numbers both rings, and only the first answered request is gone"
        );
    }

    #[test]
    fn a_correlation_id_is_kept_as_a_number_only_when_it_is_a_guid() {
        assert_eq!(
            guid("9b2d6c52-0000-4000-8000-000000000042"),
            Some(0x9b2d_6c52_0000_4000_8000_0000_0000_0042)
        );
        assert_eq!(
            guid("9B2D6C52-0000-4000-8000-00000000004F"),
            Some(0x9b2d_6c52_0000_4000_8000_0000_0000_004f)
        );
        for text in [
            "",
            "not-a-guid",
            "9b2d6c5200004000800000000000004",
            "9b2d6c52-0000-4000-8000-00000000004",
            "9b2d6c52-0000-4000-8000-0000000000420",
            "9b2d6c520-000-4000-8000-000000000042",
            "9b2d6c52-0000-4000-8000-00000000004g",
            "+b2d6c52-0000-4000-8000-000000000042",
            "{9b2d6c52-0000-4000-8000-000000000042}",
            "9b2d6c52-0000-4000-8000-000000000042 ",
            "ébé6c52-0000-4000-8000-00000000004",
        ] {
            assert_eq!(guid(text), None, "{text:?}");
        }
    }

    #[test]
    fn the_monitor_reads_the_service_time_and_the_correlation_id_of_an_answer() {
        let requests = Requests::new(3);
        let service_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_893_553_445);

        requests.record(
            arrival("/answered", 0),
            Ending {
                done: at(9),
                service_time,
                correlation_id: guid("9b2d6c52-0000-4000-8000-000000000042"),
            },
            StatusCode::OK,
            &Answerer::Route("example"),
        );

        let entries = Capture::entries(&requests);
        assert_eq!(entries[0].at(), service_time);
        assert_eq!(
            entries[0].correlation_id().as_deref(),
            Some("9b2d6c52-0000-4000-8000-000000000042")
        );
        assert_eq!(entries[0].answered_by(), Some("route:example"));
        assert_eq!(entries[0].took(), Some(Duration::from_millis(9)));
        let listed = list(&requests, &Map::new());
        assert_eq!(listed[0]["time"], "1970-01-01T00:00:00.000Z");
        assert!(
            listed[0].get("correlationId").is_none(),
            "the request list shows the fields it always has"
        );
    }

    #[test]
    fn the_answerer_labels_name_what_answered() {
        assert_eq!(Answerer::Route("graph-me").to_string(), "route:graph-me");
        assert_eq!(Answerer::Fault("slow".to_owned()).to_string(), "fault:slow");
        assert_eq!(Answerer::Management.to_string(), "management");
        assert_eq!(Answerer::Portal.to_string(), "portal");
        assert_eq!(Answerer::Unrouted.to_string(), "unrouted");
        assert_eq!(Answerer::IdentityHeader.to_string(), "identity-header");
    }
}
