//! The request log: a record of each request a listener answers, so a person can see from the
//! server's side which requests arrived when a client fails.
//!
//! Every listener records each request it answers in a ring of the last [`RING_SIZE`] entries,
//! held in memory. An entry has the time the request arrived, the listener's host, the method,
//! the path, the query with every value but `api-version` replaced by `REDACTED`, the status, how
//! long the answer took, and what answered it. An entry never holds a request body or the
//! `Authorization` header. The values taken from a header are a GUID in the answer's
//! `x-ms-correlation-request-id`, kept as a parsed `Guid`, which the monitor reads, and the client:
//! one of a fixed set of labels for the tool or Azure SDK language that the first product token of
//! the request's `User-Agent` names, so nothing a client chose reaches the log. A list with `after`
//! shows both, and the service whose route the request matches.
//!
//! `azure-double request list` and the `/api/management/requests` route list the ring, and the
//! management listing declares the operations for any generated page. With `after`, the list reads
//! forward from a sequence for a reader that follows the log, such as a view that draws each
//! request as it's answered. A reader that gets an empty page polls again with the same cursor. A
//! page stops before an earlier request that can still enter the log. Filters can omit entries,
//! and polling can't recover entries the ring has overwritten. `azure-double request show` and
//! `/api/management/requests/{sequence}` return one entry by its sequence. `azure-double start
//! --request-log <path>` also appends each entry to a file as one line of JSON.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwapOption;
use azure_double_ambient::HostTime;
use azure_double_guid::Guid;
use azure_double_monitor::{self as monitor, Capture};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::portal_extension::PortalExtension;
use azure_double_provider::{
    Bytes, Call, Field, Host, Kind, Manage, ManagementError, Operation, Output, Provider, Record,
    Reply, Response, Route,
};
use serde_json::{Map, Value, json};

use crate::management::Listeners;
use crate::{observability, utc};

/// How many entries the ring keeps by default. A new entry replaces the oldest once the ring is
/// full.
pub(crate) const RING_SIZE: usize = 1000;

/// The query parameter whose value an entry keeps.
const KEPT: &str = "api-version";

const LIST: &str = "request-list";

const SHOW: &str = "request-show";

const HOST: Field = Field {
    name: "host",
    kind: Kind::Text,
    required: false,
    summary: "Only requests to this listener, using its endpoint name from azure-double start.",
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
    summary: "At most this many entries: the newest that match, or with after, the oldest that match.",
};

const AFTER: Field = Field {
    name: "after",
    kind: Kind::Integer,
    required: false,
    summary: "Only requests after the one with this sequence. Each entry includes its sequence and, if available, its correlation ID. Send 0 to start, then the sequence of the last request you read.",
};

const SEQUENCE: Field = Field {
    name: "sequence",
    kind: Kind::Text,
    required: true,
    summary: "The request's sequence, as request list --after shows it or an Activity Log event's properties.requestSequence names it.",
};

const ENTRY: &[Field] = &[
    Field {
        name: "sequence",
        kind: Kind::Integer,
        required: false,
        summary: "The request's number in the log, counting from 1, which an Activity Log event shows as properties.requestSequence. Present with after and in request show.",
    },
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
    Field {
        name: "service",
        kind: Kind::Text,
        required: false,
        summary: "The running service whose route matches the request's listener, method and path, such as key-vault, also when a fault rule answered in front of that route or the managed identity listener refused the request. Present with after and in request show, when a running service's route matches; absent for a misdirected request, which the listener refuses before it looks up a route.",
    },
    Field {
        name: "client",
        kind: Kind::Text,
        required: false,
        summary: "The client that the first product token of the request's User-Agent header names, as one of a fixed set of labels: AZURECLI, Mozilla, curl or python-requests, or azsdk-<language> for an Azure SDK, such as azsdk-net. Present with after and in request show, when that token names one of them.",
    },
    Field {
        name: "correlationId",
        kind: Kind::Text,
        required: false,
        summary: "The GUID in the answer's x-ms-correlation-request-id header. Present with after and in request show, when the answer carried one.",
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
    /// The client, as [`client`] reads it from the `User-Agent` header.
    pub(crate) client: Option<String>,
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
    /// The service whose route the request matches, if any.
    service: Option<&'static str>,
    client: Option<String>,
    /// The GUID in the answer's correlation header, if it had one.
    correlation_id: Option<Guid>,
}

impl Entry {
    /// The entry's number as the log shows it, counting from 1 as the monitor does.
    fn number(&self) -> u64 {
        self.sequence + 1
    }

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

    /// The fields, with the entry's number and, when the entry has them, its service, its client
    /// and its answer's correlation ID, which a reader that follows the log or names one request
    /// needs.
    fn numbered_fields(&self) -> Map<String, Value> {
        let mut fields = self.fields();
        fields.insert("sequence".to_owned(), json!(self.number()));
        if let Some(service) = self.service {
            fields.insert("service".to_owned(), json!(service));
        }
        if let Some(client) = &self.client {
            fields.insert("client".to_owned(), json!(client));
        }
        if let Some(id) = self.correlation_id {
            fields.insert("correlationId".to_owned(), json!(id.to_string()));
        }
        fields
    }
}

/// How an answered request ended, beyond its status.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ending {
    /// The host's clocks when the answer was ready.
    pub(crate) done: HostTime,
    /// The service time then.
    pub(crate) service_time: SystemTime,
    /// The GUID in the answer's correlation header, if it had one.
    pub(crate) correlation_id: Option<Guid>,
    /// The service whose route the request matches, which answered it or in front of which a
    /// fault rule or another interceptor answered, if any.
    pub(crate) service: Option<&'static str>,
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
    /// The listeners a filter can name.
    listeners: Listeners,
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
            listeners: Listeners::default(),
        }
    }

    /// The same log, with the listeners the executable declares.
    pub(crate) fn with_listeners(self, listeners: Listeners) -> Self {
        Self { listeners, ..self }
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
        let sequence = self.reserve();
        self.publish(sequence, arrival, ending, status, by);
    }

    /// Claims the next sequence. Nothing lists the entry until [`publish`](Self::publish) writes
    /// it.
    fn reserve(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Writes the entry for `sequence`, which [`reserve`](Self::reserve) claimed, to the file and
    /// into its slot.
    fn publish(
        &self,
        sequence: u64,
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
            service: ending.service,
            client: arrival.client,
            correlation_id: ending.correlation_id,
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
                self.listeners.find(name).ok_or_else(|| {
                    ManagementError::invalid_input(format!(
                        "There's no listener named '{name}' for host. Name one as azure-double start names its endpoint: {}.",
                        self.listeners.names()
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
        let after = call
            .integer(AFTER.name)
            .map(|after| {
                u64::try_from(after).map_err(|_below_zero| {
                    ManagementError::invalid_input(format!(
                        "The after {after} is below 0. Send 0 to start, or the sequence of the last request you read."
                    ))
                })
            })
            .transpose()?;
        let held = self.entries();
        // Before the filters, so a filter can't hide a request that holds the later ones back.
        let end = after.and_then(|after| {
            monitor::first_unpublished(
                held.iter().map(|entry| entry.number()),
                Capture::capacity(self),
                after,
            )
        });
        let mut entries: Vec<Arc<Entry>> = held
            .into_iter()
            .filter(|entry| after.is_none_or(|after| entry.number() > after))
            .filter(|entry| end.is_none_or(|end| entry.number() < end))
            .filter(|entry| host.is_none_or(|host| entry.host == host))
            .filter(|entry| status.is_none_or(|status| entry.status.as_u16() == status))
            .filter(|entry| since.is_none_or(|since| entry.time >= since))
            .collect();
        if let Some(limit) = limit {
            if after.is_some() {
                // A reader moves forward, so the next page starts where this one stops.
                entries.truncate(limit);
            } else {
                entries.drain(..entries.len().saturating_sub(limit));
            }
        }
        Ok(Reply::List(
            entries
                .iter()
                .map(|entry| Record {
                    fields: if after.is_some() {
                        entry.numbered_fields()
                    } else {
                        entry.fields()
                    },
                    version: None,
                })
                .collect(),
        ))
    }

    /// The entry with the sequence the call names, while the ring still holds it.
    fn show(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let text = call.text(SEQUENCE.name).unwrap_or_default();
        let number = Some(text)
            .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|text| text.parse::<u64>().ok())
            .filter(|number| *number > 0)
            .ok_or_else(|| {
                ManagementError::invalid_input(format!(
                    "The sequence '{text}' isn't a request's number. Send a whole number from 1, such as a sequence that azure-double request list --after 0 shows."
                ))
            })?;
        self.slots[slot_index(number - 1, self.slots.len())]
            .load_full()
            .filter(|entry| entry.number() == number)
            .map(|entry| {
                Reply::Item(Record {
                    fields: entry.numbered_fields(),
                    version: None,
                })
            })
            .ok_or_else(|| {
                ManagementError::not_found(format!(
                    "The request log does not hold request {number}. Run azure-double request list --after 0 to read the available entries."
                ))
            })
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

/// The tools the log names, each by the first product token of its `User-Agent`, which is also the
/// label the log writes.
const TOOLS: &[&str] = &["AZURECLI", "Mozilla", "curl", "python-requests"];

/// The Azure SDK languages the log names. An Azure SDK's first product token starts
/// `azsdk-<language>-` and goes on with the package's name, and the log writes `azsdk-<language>`.
const SDK_LANGUAGES: &[&str] = &["cpp", "go", "java", "js", "net", "python", "rust"];

/// The client a `User-Agent` value names, as one of a fixed set of labels. The value's first
/// product token (RFC 9110, section 10.1.5), the text before the first `/` or whitespace, names a
/// client when it is one of [`TOOLS`], or `azsdk-<language>-` and a package name for one of
/// [`SDK_LANGUAGES`]. Any other value names no client, so nothing a client chose reaches the log,
/// a secret sent as the whole header included.
pub(crate) fn client(user_agent: &[u8]) -> Option<String> {
    let token = user_agent
        .split(|byte| *byte == b'/' || byte.is_ascii_whitespace())
        .next()?;
    if let Some(tool) = TOOLS.iter().find(|tool| tool.as_bytes() == token) {
        return Some((*tool).to_owned());
    }
    let rest = token.strip_prefix(b"azsdk-")?;
    SDK_LANGUAGES
        .iter()
        .find(|language| {
            rest.strip_prefix(language.as_bytes())
                .and_then(|rest| rest.strip_prefix(b"-"))
                .is_some_and(|package| !package.is_empty())
        })
        .map(|language| format!("azsdk-{language}"))
}

/// The header whose value ties an answer to the rest of one operation.
pub(crate) const CORRELATION_ID: &str = "x-ms-correlation-request-id";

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

    fn portal(&self) -> Option<(&'static str, PortalExtension)> {
        Some((observability::PROVIDER_ID, observability::EXTENSION))
    }

    fn management(&self) -> Vec<Operation> {
        vec![
            Operation {
                id: LIST,
                summary: "List the requests the listeners answered, oldest first, with what answered each.",
                noun: "request",
                verb: "list",
                method: Method::GET,
                path: "/requests",
                input: &[HOST, STATUS, SINCE, LIMIT, AFTER],
                output: Output::List(ENTRY),
            },
            Operation {
                id: SHOW,
                summary: "Show one request by its sequence, while the request log still holds it.",
                noun: "request",
                verb: "show",
                method: Method::GET,
                path: "/requests/{sequence}",
                input: &[SEQUENCE],
                output: Output::Item(ENTRY),
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == SHOW {
            self.show(call)
        } else {
            self.list(call)
        }
    }
}

impl Capture for Requests {
    fn capacity(&self) -> NonZeroUsize {
        NonZeroUsize::new(self.slots.len()).expect("a recorder has at least one slot")
    }

    /// The answered requests as the monitor reads them, oldest first, each with the number that
    /// the request list shows.
    fn entries(&self) -> Vec<monitor::Entry> {
        self.entries()
            .into_iter()
            .map(|entry| {
                let seen = monitor::Entry::new(
                    entry.number(),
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
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: u64) -> HostTime {
        HostTime {
            system: SystemTime::UNIX_EPOCH + Duration::from_millis(millis),
            monotonic: Duration::from_millis(millis),
        }
    }

    /// An ending at `done`, on the same service time as the host's, with no correlation ID.
    fn ending(done: HostTime) -> Ending {
        Ending {
            done,
            service_time: done.system,
            correlation_id: None,
            service: None,
        }
    }

    fn arrival(path: &str, millis: u64) -> Arrival {
        Arrival {
            host: Host::Graph,
            method: Method::GET,
            path: path.to_owned(),
            query: None,
            client: None,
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
    fn the_monitor_reads_the_service_time_and_the_correlation_id_of_an_answer() {
        let requests = Requests::new(3);
        let service_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_893_553_445);

        requests.record(
            arrival("/answered", 0),
            Ending {
                done: at(9),
                service_time,
                correlation_id: "9b2d6c52-0000-4000-8000-000000000042".parse().ok(),
                service: None,
            },
            StatusCode::OK,
            &Answerer::Route("example"),
        );

        let entries = Capture::entries(&requests);
        assert_eq!(entries[0].sequence(), 1);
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
    fn the_monitor_reads_the_requests_the_ring_still_holds_oldest_first() {
        let requests = Requests::new(2);
        for path in ["/a", "/b", "/c"] {
            requests.record(
                arrival(path, 0),
                ending(at(0)),
                StatusCode::OK,
                &Answerer::Unrouted,
            );
        }

        let seen: Vec<(u64, String)> = Capture::entries(&requests)
            .iter()
            .map(|entry| (entry.sequence(), entry.path().to_owned()))
            .collect();

        assert_eq!(seen, [(2, "/b".to_owned()), (3, "/c".to_owned())]);
    }

    fn record_paths(requests: &Requests, paths: &[&str]) {
        for path in paths {
            requests.record(
                arrival(path, 0),
                ending(at(0)),
                StatusCode::OK,
                &Answerer::Unrouted,
            );
        }
    }

    /// The sequences a list with `after` and `limit`, if any, returns.
    fn page(requests: &Requests, after: u64, limit: Option<u64>) -> Vec<u64> {
        let mut input = Map::from_iter([("after".to_owned(), json!(after))]);
        if let Some(limit) = limit {
            input.insert("limit".to_owned(), json!(limit));
        }
        list(requests, &input)
            .iter()
            .map(|entry| entry["sequence"].as_u64().expect("a sequence"))
            .collect()
    }

    #[test]
    fn after_pages_forward_with_the_numbers_the_monitor_gives() {
        let requests = Requests::new(10);
        record_paths(&requests, &["/a", "/b", "/c", "/d", "/e"]);

        assert_eq!(
            page(&requests, 1, Some(2)),
            [2, 3],
            "limit keeps the oldest"
        );
        assert_eq!(page(&requests, 3, None), [4, 5]);
        assert_eq!(page(&requests, 5, None), Vec::<u64>::new());
        let monitor: Vec<u64> = Capture::entries(&requests)
            .iter()
            .map(monitor::Entry::sequence)
            .collect();
        assert_eq!(monitor, [1, 2, 3, 4, 5]);
    }

    #[test]
    fn after_a_wrapped_ring_starts_at_the_oldest_request_still_held() {
        let requests = Requests::new(2);
        record_paths(&requests, &["/a", "/b", "/c"]);

        assert_eq!(page(&requests, 0, None), [2, 3]);
    }

    #[test]
    fn after_stops_at_a_request_not_yet_published_and_then_delivers_it() {
        let requests = Requests::new(10);
        record_paths(&requests, &["/a", "/b"]);
        let held = requests.reserve();
        record_paths(&requests, &["/d", "/e"]);

        assert_eq!(
            page(&requests, 0, None),
            [1, 2],
            "3 isn't published, so 4 and 5 wait"
        );
        assert_eq!(page(&requests, 2, None), Vec::<u64>::new());
        assert_eq!(
            list(&requests, &Map::new()).len(),
            4,
            "a plain list doesn't wait"
        );

        requests.publish(
            held,
            arrival("/c", 0),
            ending(at(0)),
            StatusCode::OK,
            &Answerer::Unrouted,
        );

        assert_eq!(page(&requests, 2, None), [3, 4, 5]);
    }

    #[test]
    fn after_stops_before_the_filters_apply() {
        let requests = Requests::new(10);
        record_paths(&requests, &["/a"]);
        let _held = requests.reserve();
        record_paths(&requests, &["/c"]);

        let filtered = list(
            &requests,
            &Map::from_iter([
                ("after".to_owned(), json!(1)),
                ("status".to_owned(), json!(200)),
            ]),
        );

        assert!(
            filtered.is_empty(),
            "a filter must not hide the request that holds 3 back: {filtered:?}"
        );
    }

    #[test]
    fn after_reads_past_a_published_request_the_filters_leave_out() {
        let requests = Requests::new(10);
        requests.record(
            arrival("/a", 0),
            ending(at(0)),
            StatusCode::NOT_FOUND,
            &Answerer::Unrouted,
        );
        record_paths(&requests, &["/b"]);

        let filtered = list(
            &requests,
            &Map::from_iter([
                ("after".to_owned(), json!(0)),
                ("status".to_owned(), json!(200)),
            ]),
        );

        let shown: Vec<(&Value, &Value)> = filtered
            .iter()
            .map(|entry| (&entry["sequence"], &entry["path"]))
            .collect();
        assert_eq!(
            shown,
            [(&json!(2), &json!("/b"))],
            "1 is in the log, so leaving it out mustn't end the page before 2"
        );
    }

    #[test]
    fn after_passes_a_request_not_yet_published_once_a_newer_one_takes_its_slot() {
        let requests = Requests::new(2);
        record_paths(&requests, &["/a"]);
        let _lost = requests.reserve();
        assert_eq!(page(&requests, 0, None), [1]);

        record_paths(&requests, &["/c", "/d"]);

        assert_eq!(page(&requests, 0, None), [3, 4], "2 can't be published now");
    }

    #[test]
    fn show_finds_a_request_only_while_its_slot_holds_it() {
        let requests = Requests::new(2);
        record_paths(&requests, &["/a"]);
        let held = requests.reserve();
        let show = |sequence: &str| {
            requests.manage(&Manage {
                operation: SHOW,
                input: &Map::from_iter([("sequence".to_owned(), json!(sequence))]),
                if_match: None,
                origins: &azure_double_provider::Origins::default(),
            })
        };

        match show("1") {
            Ok(Reply::Item(record)) => {
                assert_eq!(record.fields["sequence"], 1);
                assert_eq!(record.fields["path"], "/a");
            }
            other => panic!("request 1: {other:?}"),
        }
        assert_eq!(held, 1);
        for missing in ["2", "3"] {
            let error = show(missing).expect_err("no request");
            assert_eq!(error.status, StatusCode::NOT_FOUND, "{missing}: {error:?}");
            assert_eq!(
                error.message,
                format!(
                    "The request log does not hold request {missing}. Run azure-double request list --after 0 to read the available entries."
                )
            );
        }
        record_paths(&requests, &["/c", "/d"]);
        assert_eq!(
            show("1").expect_err("dropped").status,
            StatusCode::NOT_FOUND
        );
        for invalid in ["0", "-1", "+3", "x", ""] {
            let error = show(invalid).expect_err("not a number");
            assert_eq!(
                error.status,
                StatusCode::BAD_REQUEST,
                "{invalid}: {error:?}"
            );
        }
    }

    #[test]
    fn the_activity_log_reads_retained_writes_after_a_small_recorder_wraps() {
        let requests = Arc::new(Requests::new(2));
        let group = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1";
        for _ in 0..3 {
            let mut arrival = arrival(group, 0);
            arrival.host = Host::ResourceManager;
            arrival.method = Method::PUT;
            requests.record(
                arrival,
                ending(at(1)),
                StatusCode::CREATED,
                &Answerer::Route("groups"),
            );
        }

        let monitor = monitor::Monitor::new(requests);
        let page = monitor.activity_log(
            &monitor::ActivityFilter::default(),
            monitor::Page { after: 0, limit: 1 },
        );
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.events[0]["properties"]["requestSequence"], "2");
        assert_eq!(page.next, Some(2));
        let page = monitor.activity_log(
            &monitor::ActivityFilter::default(),
            monitor::Page { after: 2, limit: 1 },
        );
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.events[0]["properties"]["requestSequence"], "3");
        assert_eq!(page.next, None);
    }

    #[test]
    fn a_write_a_route_answered_is_an_activity_log_event_and_one_nothing_served_is_not() {
        let requests = Arc::new(Requests::new(10));
        let service_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_893_553_445);
        let group = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1";
        for (method, by, status) in [
            (Method::PUT, Answerer::Route("groups"), StatusCode::CREATED),
            (Method::PUT, Answerer::Unrouted, StatusCode::NOT_FOUND),
            (
                Method::DELETE,
                Answerer::Misdirected,
                StatusCode::MISDIRECTED_REQUEST,
            ),
            (Method::GET, Answerer::Route("groups"), StatusCode::OK),
            (
                Method::DELETE,
                Answerer::Route("groups"),
                StatusCode::NOT_FOUND,
            ),
        ] {
            let mut arrival = arrival(group, 0);
            arrival.host = Host::ResourceManager;
            arrival.method = method;
            requests.record(
                arrival,
                Ending {
                    done: at(1),
                    service_time,
                    correlation_id: "9b2d6c52-0000-4000-8000-000000000042".parse().ok(),
                    service: None,
                },
                status,
                &by,
            );
        }

        let monitor = monitor::Monitor::new(Arc::clone(&requests) as Arc<dyn Capture>);
        let events = monitor
            .activity_log(
                &monitor::ActivityFilter::default(),
                monitor::Page::default(),
            )
            .events;

        let seen: Vec<(&Value, &Value, &Value)> = events
            .iter()
            .map(|event| {
                (
                    &event["properties"]["requestSequence"],
                    &event["operationName"]["value"],
                    &event["status"]["value"],
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    &json!("1"),
                    &json!("Microsoft.Resources/subscriptions/resourceGroups/write"),
                    &json!("Succeeded")
                ),
                (
                    &json!("5"),
                    &json!("Microsoft.Resources/subscriptions/resourceGroups/delete"),
                    &json!("Failed")
                ),
            ]
        );
        assert_eq!(
            events[0]["correlationId"],
            "9b2d6c52-0000-4000-8000-000000000042"
        );
        assert_eq!(events[0]["eventTimestamp"], "2030-01-02T03:04:05.0000000Z");
    }

    #[test]
    fn no_query_value_reaches_what_the_monitor_reads() {
        let requests = Requests::new(3);
        let mut arrival = arrival("/subscriptions/s/resourceGroups/rg1", 0);
        arrival.host = Host::ResourceManager;
        arrival.method = Method::PUT;
        arrival.query = Some("api-version=2020-01-01&sig=QUERY-SECRET-5d2e".to_owned());
        requests.record(
            arrival,
            ending(at(0)),
            StatusCode::OK,
            &Answerer::Route("groups"),
        );

        let monitor = monitor::Monitor::new(Arc::new(requests) as Arc<dyn Capture>);
        let events = monitor
            .activity_log(
                &monitor::ActivityFilter::default(),
                monitor::Page::default(),
            )
            .events;
        let entries = monitor.list(&monitor::Filter::default(), monitor::Page::default());

        assert_eq!(events.len(), 1);
        let seen = format!("{events:?} {:?}", entries.entries);
        assert!(!seen.contains("QUERY-SECRET-5d2e"), "{seen}");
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
