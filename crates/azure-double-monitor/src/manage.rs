//! The monitor's management operations: `azure-double monitor list` and `monitor show`.
//!
//! Both read. The monitor changes only when the server tells it about a request, so there is no
//! operation that writes. Each reply carries only what the monitor keeps: a request's sequence,
//! service time, listener, method, path, and how it ended.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Field, Host, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::Monitor;
use crate::entry::Entry;
use crate::filter::{DEFAULT_PAGE_SIZE, Filter, Page, StatusClass};
use crate::instant::instant;

const LIST: &str = "monitor-list";
const SHOW: &str = "monitor-show";

/// 1601-01-01T00:00:00Z in nanoseconds from the Unix epoch: the earliest time every platform's
/// `SystemTime` holds.
const EARLIEST_NANOS: i128 = -11_644_473_600 * 1_000_000_000;

/// 9999-12-31T23:59:59.999999999Z in nanoseconds from the Unix epoch: the latest time an Azure
/// timestamp names.
const LATEST_NANOS: i128 = 253_402_300_799 * 1_000_000_000 + 999_999_999;

const LISTENER: Field = Field {
    name: "listener",
    kind: Kind::Text,
    required: false,
    summary: "Only requests that arrived on this listener, named as azure-double start names its endpoint: portal, resourceManager, authority, graph, keyVault, or managedIdentity.",
};

const STATUS_CLASS: Field = Field {
    name: "statusClass",
    kind: Kind::Text,
    required: false,
    summary: "Only requests that ended in this class: 1xx, 2xx, 3xx, 4xx, 5xx, or aborted for a connection that ended before Azure Double produced a status.",
};

const METHOD: Field = Field {
    name: "method",
    kind: Kind::Text,
    required: false,
    summary: "Only requests with this HTTP method, such as PUT. The case of the letters doesn't matter.",
};

const PATH_PREFIX: Field = Field {
    name: "pathPrefix",
    kind: Kind::Text,
    required: false,
    summary: "Only requests whose path starts with this text, ignoring the case of letters.",
};

const SINCE: Field = Field {
    name: "since",
    kind: Kind::Text,
    required: false,
    summary: "Only results that ended at or after this time, written as RFC 3339 such as 2030-01-02T03:04:05Z, or as a time this command shows, from year 1601 to 9999.",
};

const UNTIL: Field = Field {
    name: "until",
    kind: Kind::Text,
    required: false,
    summary: "Only results that ended at or before this time, written as RFC 3339 such as 2030-01-02T03:04:05Z, or as a time this command shows, from year 1601 to 9999.",
};

const AFTER: Field = Field {
    name: "after",
    kind: Kind::Integer,
    required: false,
    summary: "Only results for requests after the one with this sequence. To read the next page, pass the sequence of the last request you read. Start with 0.",
};

const LIMIT: Field = Field {
    name: "limit",
    kind: Kind::Integer,
    required: false,
    summary: "At most this many results, the oldest that match. Without it, a page holds up to 1000.",
};

const SEQUENCE: Field = Field {
    name: "sequence",
    kind: Kind::Text,
    required: true,
    summary: "The request's sequence, as monitor list shows it.",
};

const REQUEST: &[Field] = &[
    Field {
        name: "sequence",
        kind: Kind::Integer,
        required: true,
        summary: "The request's place in the order requests ended, from 1. It names the request even after the monitor drops older ones.",
    },
    Field {
        name: "time",
        kind: Kind::Text,
        required: true,
        summary: "When the request ended, as the service clock reads it, in UTC to a tenth of a microsecond.",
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
        summary: "The request's path, without its query string.",
    },
    Field {
        name: "outcome",
        kind: Kind::Text,
        required: true,
        summary: "status when Azure Double produced a status, or aborted when the connection ended before it did. A client that closes its side of the connection, or leaves, before the answer is ready ends the connection.",
    },
    Field {
        name: "status",
        kind: Kind::Integer,
        required: false,
        summary: "The HTTP status Azure Double produced, left out for an aborted request. The client may not have received it.",
    },
    Field {
        name: "correlationId",
        kind: Kind::Text,
        required: false,
        summary: "The x-ms-correlation-request-id the response carried when it was a GUID, left out when it carried none or a value that wasn't one.",
    },
    Field {
        name: "answeredBy",
        kind: Kind::Text,
        required: false,
        summary: "What answered the request, as azure-double request list shows it, such as route:<id> or unrouted. Left out for an aborted request, which nothing answered.",
    },
    Field {
        name: "durationMs",
        kind: Kind::Integer,
        required: false,
        summary: "How long the answer took, in milliseconds on the host's monotonic clock. Left out for an aborted request.",
    },
];

/// The operations the monitor declares.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation {
            id: LIST,
            summary: "List the requests that entered Azure Double on any listener, oldest first, with how each ended.",
            noun: "monitor",
            verb: "list",
            method: Method::GET,
            path: "/monitor/requests",
            input: &[
                LISTENER,
                STATUS_CLASS,
                METHOD,
                PATH_PREFIX,
                SINCE,
                UNTIL,
                AFTER,
                LIMIT,
            ],
            output: Output::List(REQUEST),
        },
        Operation {
            id: SHOW,
            summary: "Show one request by its sequence.",
            noun: "monitor",
            verb: "show",
            method: Method::GET,
            path: "/monitor/requests/{sequence}",
            input: &[SEQUENCE],
            output: Output::Item(REQUEST),
        },
    ]
}

impl Monitor {
    /// Runs the management operation `call` names.
    pub(crate) fn run(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        match call.operation {
            LIST => self.list_requests(call),
            SHOW => self.show_request(call),
            other => Err(ManagementError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "ProviderError",
                format!(
                    "The monitor doesn't declare the operation '{other}'. This is a bug in the monitor; report it with the command you ran."
                ),
            )),
        }
    }

    fn list_requests(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let filter = Filter {
            listener: listener(call)?,
            status_class: status_class(call)?,
            method: method(call)?,
            path_prefix: call.text(PATH_PREFIX.name).map(str::to_owned),
            since: time(call, &SINCE)?,
            until: time(call, &UNTIL)?,
        };
        let listing = self.list(&filter, page(call)?);
        Ok(Reply::List(
            listing
                .entries
                .iter()
                .map(|entry| record(entry_fields(entry)))
                .collect(),
        ))
    }

    fn show_request(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let text = call.text(SEQUENCE.name).unwrap_or_default();
        let sequence = text
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| text.parse::<u64>().ok())
            .flatten()
            .ok_or_else(|| {
                ManagementError::invalid_input(format!(
                    "The sequence '{text}' isn't a request's sequence. Send the number that 'azure-double monitor list' shows in its SEQUENCE column."
                ))
            })?;
        let entry = self.get(sequence).ok_or_else(|| {
            ManagementError::not_found(format!(
                "The monitor holds no request with the sequence {sequence}. It numbers requests from 1 in the order they end, and the request recorder keeps only the newest ones, so an older request is gone. Run 'azure-double monitor list' to see the sequences it holds."
            ))
        })?;
        Ok(Reply::Item(record(entry_fields(&entry))))
    }
}

fn record(fields: Map<String, Value>) -> Record {
    Record {
        fields,
        version: None,
    }
}

/// A request as a management item.
fn entry_fields(entry: &Entry) -> Map<String, Value> {
    let mut fields = Map::new();
    fields.insert("sequence".to_owned(), json!(entry.sequence()));
    fields.insert("time".to_owned(), json!(instant(entry.at()).0));
    fields.insert("host".to_owned(), json!(entry.host().name()));
    fields.insert("method".to_owned(), json!(entry.method()));
    fields.insert("path".to_owned(), json!(entry.path()));
    match entry.status() {
        Some(status) => {
            fields.insert("outcome".to_owned(), json!("status"));
            fields.insert("status".to_owned(), json!(status.as_u16()));
        }
        None => {
            fields.insert("outcome".to_owned(), json!("aborted"));
        }
    }
    if let Some(id) = entry.correlation_id() {
        fields.insert("correlationId".to_owned(), json!(id));
    }
    if let Some(by) = entry.answered_by() {
        fields.insert("answeredBy".to_owned(), json!(by));
    }
    if let Some(took) = entry.took() {
        fields.insert(
            "durationMs".to_owned(),
            json!(u64::try_from(took.as_millis()).unwrap_or(u64::MAX)),
        );
    }
    fields
}

fn listener(call: &Manage<'_>) -> Result<Option<Host>, ManagementError> {
    call.text(LISTENER.name)
        .map(|name| {
            Host::from_name(name).ok_or_else(|| {
                let names: Vec<&str> = Host::ALL.iter().map(|host| host.name()).collect();
                ManagementError::invalid_input(format!(
                    "'{name}' isn't a listener. Name one as azure-double start names its endpoint: {}.",
                    or_list(&names)
                ))
            })
        })
        .transpose()
}

fn status_class(call: &Manage<'_>) -> Result<Option<StatusClass>, ManagementError> {
    call.text(STATUS_CLASS.name)
        .map(|name| {
            StatusClass::from_name(name).ok_or_else(|| {
                let names: Vec<&str> = StatusClass::ALL.iter().map(|class| class.name()).collect();
                ManagementError::invalid_input(format!(
                    "'{name}' isn't a statusClass. Send {}.",
                    or_list(&names)
                ))
            })
        })
        .transpose()
}

fn method(call: &Manage<'_>) -> Result<Option<Method>, ManagementError> {
    call.text(METHOD.name)
        .map(|name| {
            Method::from_bytes(name.to_ascii_uppercase().as_bytes()).map_err(|_unsupported| {
                ManagementError::invalid_input(format!(
                    "'{name}' isn't an HTTP method. Send the method of the requests you want, such as GET or PUT, for method."
                ))
            })
        })
        .transpose()
}

/// The time input `field`, or `None` when the call left it out.
fn time(call: &Manage<'_>, field: &Field) -> Result<Option<SystemTime>, ManagementError> {
    let Some(text) = call.text(field.name) else {
        return Ok(None);
    };
    OffsetDateTime::parse(text, &Rfc3339)
        .ok()
        .and_then(system_time)
        .map(Some)
        .ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "The {} time '{text}' isn't a time the monitor can compare. Send an RFC 3339 time from year 1601 to 9999, such as 2030-01-02T03:04:05Z, or a time this command shows.",
                field.name
            ))
        })
}

/// `at` as a `SystemTime`, or `None` when it's outside years 1601 to 9999.
fn system_time(at: OffsetDateTime) -> Option<SystemTime> {
    let nanos = at.unix_timestamp_nanos();
    if !(EARLIEST_NANOS..=LATEST_NANOS).contains(&nanos) {
        return None;
    }
    let magnitude = nanos.unsigned_abs();
    let whole = Duration::new(
        u64::try_from(magnitude / 1_000_000_000).ok()?,
        u32::try_from(magnitude % 1_000_000_000).ok()?,
    );
    if nanos >= 0 {
        UNIX_EPOCH.checked_add(whole)
    } else {
        UNIX_EPOCH.checked_sub(whole)
    }
}

fn page(call: &Manage<'_>) -> Result<Page, ManagementError> {
    let after = call
        .integer(AFTER.name)
        .map(|after| {
            u64::try_from(after).map_err(|_negative| {
                ManagementError::invalid_input(format!(
                    "The after value {after} is below 0. Send 0 to start at the oldest request, or the sequence of the last request you read."
                ))
            })
        })
        .transpose()?
        .unwrap_or(0);
    let limit = call
        .integer(LIMIT.name)
        .map(|limit| {
            if limit < 1 {
                return Err(ManagementError::invalid_input(format!(
                    "The limit {limit} is too small. Send 1 or more, or leave out limit to list up to {DEFAULT_PAGE_SIZE}."
                )));
            }
            Ok(usize::try_from(limit).unwrap_or(usize::MAX))
        })
        .transpose()?
        .unwrap_or(DEFAULT_PAGE_SIZE);
    Ok(Page { after, limit })
}

/// `a, b, or c`.
fn or_list(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{}, or {last}", rest.join(", ")),
        None => String::new(),
    }
}
