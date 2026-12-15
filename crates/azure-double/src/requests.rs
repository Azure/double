//! The request log: a record of each request a listener answers, so a person can see from the
//! server's side which requests arrived when a client fails.
//!
//! Every listener records each request it answers in a ring of the last [`RING_SIZE`] entries,
//! held in memory. An entry has the time the request arrived, the listener's host, the method,
//! the path, the query with every value but `api-version` replaced by `REDACTED`, the status, how
//! long the answer took, and what answered it. An entry never holds a header, a body, or any
//! other part of a request, so tokens and credentials never reach it.
//!
//! `azure-double request list` and the `/api/management/requests` route list the ring, and the
//! management listing declares the operation for any generated page. `azure-double start
//! --request-log <path>` also appends each entry to a file as one line of JSON.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use arc_swap::ArcSwapOption;
use azure_double_ambient::HostTime;
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Host, Kind, Manage, ManagementError, Operation, Output, Provider, Record,
    Reply, Response, Route,
};
use serde_json::{Map, Value, json};

use crate::faults::host_names;
use crate::utc;

/// How many entries the ring keeps by default. A new entry replaces the oldest once the ring is
/// full.
pub(crate) const RING_SIZE: usize = 1000;

/// The query parameter whose value an entry keeps.
const KEPT: &str = "api-version";

const LIST: &str = "request-list";

const HOST: Field = Field {
    name: "host",
    kind: Kind::Text,
    required: false,
    summary: "Only requests to this listener, named as azure-double start names its endpoint: portal, resourceManager, authority, graph, keyVault, or devOps.",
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
        summary: "What answered: route:<id> for a provider route, fault:<name> for a fault rule, interceptor for another provider interceptor, management for the management API, portal for the portal itself, identity-header when the managed identity listener refuses an App Service request without its secret, metadata-header when it refuses an IMDS request without the Metadata: true header, unrouted when nothing serves the path, or misdirected when an HTTPS listener answered 421 Misdirected Request.",
    },
];

/// What answered a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answerer {
    /// The provider route with this ID.
    Route(&'static str),
    /// The fault rule with this name.
    Fault(String),
    /// A provider intercepted the request without a fault rule.
    Interceptor,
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
            Self::Interceptor => f.write_str("interceptor"),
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
    /// The order in which requests were answered, starting at 0.
    sequence: u64,
    /// Milliseconds since the Unix epoch when the request arrived.
    time: u64,
    host: Host,
    method: Method,
    path: String,
    /// The redacted query.
    query: String,
    status: u16,
    duration_ms: u64,
    answered_by: String,
}

impl Entry {
    fn fields(&self) -> Map<String, Value> {
        Map::from_iter([
            ("time".to_owned(), json!(utc::format_millis(self.time))),
            ("host".to_owned(), json!(self.host.name())),
            ("method".to_owned(), json!(self.method.as_str())),
            ("path".to_owned(), json!(self.path)),
            ("query".to_owned(), json!(self.query)),
            ("status".to_owned(), json!(self.status)),
            ("durationMs".to_owned(), json!(self.duration_ms)),
            ("answeredBy".to_owned(), json!(self.answered_by)),
        ])
    }
}

/// The request log of one instance.
///
/// Recording takes no lock. Each entry claims the next sequence number from a counter and swaps
/// itself into the slot the number names, keeping a newer entry that got there first, so racing
/// listeners lose no entry while fewer than the ring's size are in flight.
///
/// An entry writes its file line right after it claims its number, with nothing between them that
/// yields. The server records every request on its one thread, so the file holds entries in the
/// order the ring lists them.
#[derive(Debug)]
pub(crate) struct Requests {
    slots: Box<[ArcSwapOption<Entry>]>,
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
    /// A log that keeps the last `capacity` entries, at least one, in memory only.
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            slots: (0..capacity.max(1))
                .map(|_| ArcSwapOption::empty())
                .collect(),
            next: AtomicU64::new(0),
            file: ArcSwapOption::empty(),
        }
    }

    /// Appends each entry recorded from now on to `file` as well, as one line of JSON.
    pub(crate) fn append_to(&self, file: File) {
        self.file.store(Some(Arc::new(file)));
    }

    /// Records a request that arrived as `arrival` and was answered at `done` with `status` by
    /// `by`.
    pub(crate) fn record(
        &self,
        arrival: Arrival,
        done: HostTime,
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
            done.monotonic
                .saturating_sub(arrival.at.monotonic)
                .as_millis(),
        )
        .unwrap_or(u64::MAX);
        let sequence = self.next.fetch_add(1, Ordering::Relaxed);
        let entry = Arc::new(Entry {
            sequence,
            time,
            host: arrival.host,
            method: arrival.method,
            path: arrival.path,
            query: arrival.query.as_deref().map(redact).unwrap_or_default(),
            status: status.as_u16(),
            duration_ms,
            answered_by: by.to_string(),
        });
        if let Some(file) = self.file.load().as_deref() {
            self.append(file, &entry);
        }
        let slot = &self.slots[slot_index(sequence, self.slots.len())];
        slot.rcu(|current| match current {
            Some(newer) if newer.sequence > sequence => Some(Arc::clone(newer)),
            _ => Some(Arc::clone(&entry)),
        });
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

    /// The entries in the ring, in the order their requests were answered.
    fn entries(&self) -> Vec<Arc<Entry>> {
        let mut entries: Vec<Arc<Entry>> = self
            .slots
            .iter()
            .filter_map(ArcSwapOption::load_full)
            .collect();
        entries.sort_by_key(|entry| entry.sequence);
        entries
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
            .entries()
            .into_iter()
            .filter(|entry| host.is_none_or(|host| entry.host == host))
            .filter(|entry| status.is_none_or(|status| entry.status == status))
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

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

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

    fn list(requests: &Requests, input: &Map<String, Value>) -> Vec<Map<String, Value>> {
        match requests.manage(&Manage {
            operation: LIST,
            input,
            if_match: None,
            origins: &azure_double_provider::Origins::default(),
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
                at(index + 7),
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
                            at(0),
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
    fn the_answerer_labels_name_what_answered() {
        assert_eq!(Answerer::Route("graph-me").to_string(), "route:graph-me");
        assert_eq!(Answerer::Fault("slow".to_owned()).to_string(), "fault:slow");
        assert_eq!(Answerer::Interceptor.to_string(), "interceptor");
        assert_eq!(Answerer::Management.to_string(), "management");
        assert_eq!(Answerer::Portal.to_string(), "portal");
        assert_eq!(Answerer::Unrouted.to_string(), "unrouted");
        assert_eq!(Answerer::IdentityHeader.to_string(), "identity-header");
    }
}
