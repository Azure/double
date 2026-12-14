//! The monitor's management operation, `azure-double monitor activity-log list`.
//!
//! It reads. The monitor changes only when the server tells it about a request, so there is no
//! operation that writes. Each event is built from what the monitor keeps of a Resource Manager
//! write: its sequence, service time, method, path, and status. The list of every request is
//! `azure-double request list`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::Monitor;
use crate::activity_log::ActivityFilter;
use crate::filter::{DEFAULT_PAGE_SIZE, Page};

const ACTIVITY_LOG: &str = "monitor-activity-log-list";

/// 1601-01-01T00:00:00Z in nanoseconds from the Unix epoch: the earliest time every platform's
/// `SystemTime` holds.
const EARLIEST_NANOS: i128 = -11_644_473_600 * 1_000_000_000;

/// 9999-12-31T23:59:59.999999999Z in nanoseconds from the Unix epoch: the latest time an Azure
/// timestamp names.
const LATEST_NANOS: i128 = 253_402_300_799 * 1_000_000_000 + 999_999_999;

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
    summary: "Only results for requests after the one with this sequence. To read the next page, pass the sequence of the last request you read, which an Activity Log event shows as properties.requestSequence. Start with 0.",
};

const LIMIT: Field = Field {
    name: "limit",
    kind: Kind::Integer,
    required: false,
    summary: "At most this many results, the oldest that match. Without it, a page holds up to 1000.",
};

const SUBSCRIPTION_ID: Field = Field {
    name: "subscriptionId",
    kind: Kind::Text,
    required: false,
    summary: "Only events in this subscription, ignoring the case of letters.",
};

const RESOURCE_GROUP_NAME: Field = Field {
    name: "resourceGroupName",
    kind: Kind::Text,
    required: false,
    summary: "Only events in this resource group, ignoring the case of letters.",
};

const EVENT: &[Field] = &[
    Field {
        name: "eventTimestamp",
        kind: Kind::Text,
        required: true,
        summary: "When the write ended, in UTC to a tenth of a microsecond.",
    },
    Field {
        name: "level",
        kind: Kind::Text,
        required: true,
        summary: "Informational for a write that succeeded, or Error for one that failed.",
    },
    Field {
        name: "resourceId",
        kind: Kind::Text,
        required: true,
        summary: "The ID of the resource the write named.",
    },
    Field {
        name: "subscriptionId",
        kind: Kind::Text,
        required: true,
        summary: "The subscription the resource is in.",
    },
    Field {
        name: "resourceGroupName",
        kind: Kind::Text,
        required: false,
        summary: "The resource group the resource is in, left out for a resource that has none.",
    },
    Field {
        name: "correlationId",
        kind: Kind::Text,
        required: true,
        summary: "The x-ms-correlation-request-id the response carried when it was a GUID, or a GUID that the monitor builds from the request's sequence.",
    },
    Field {
        name: "eventDataId",
        kind: Kind::Text,
        required: true,
        summary: "The event's ID, which is unique to the event.",
    },
    Field {
        name: "id",
        kind: Kind::Text,
        required: true,
        summary: "The event's full ID: its resource ID, its event ID, and its time in ticks.",
    },
    Field {
        name: "operationId",
        kind: Kind::Text,
        required: true,
        summary: "The ID of the operation the event belongs to, which equals its correlation ID.",
    },
    Field {
        name: "submissionTimestamp",
        kind: Kind::Text,
        required: true,
        summary: "When the event was recorded, which is the time the write ended.",
    },
    Field {
        name: "operationName",
        kind: Kind::Document,
        required: true,
        summary: "The operation, such as Microsoft.Storage/storageAccounts/write, as a value and a localizedValue.",
    },
    Field {
        name: "status",
        kind: Kind::Document,
        required: true,
        summary: "Succeeded or Failed, as a value and a localizedValue.",
    },
    Field {
        name: "subStatus",
        kind: Kind::Document,
        required: true,
        summary: "The reason phrase of the HTTP status, as a value and a localizedValue.",
    },
    Field {
        name: "eventName",
        kind: Kind::Document,
        required: true,
        summary: "The kind of event, always EndRequest, as a value and a localizedValue.",
    },
    Field {
        name: "category",
        kind: Kind::Document,
        required: true,
        summary: "The category of the event, always Administrative, as a value and a localizedValue.",
    },
    Field {
        name: "resourceProviderName",
        kind: Kind::Document,
        required: true,
        summary: "The resource provider, such as Microsoft.Storage, as a value and a localizedValue.",
    },
    Field {
        name: "resourceType",
        kind: Kind::Document,
        required: true,
        summary: "The resource type, such as Microsoft.Storage/storageAccounts, as a value and a localizedValue.",
    },
    Field {
        name: "httpRequest",
        kind: Kind::Document,
        required: true,
        summary: "The write's HTTP request, which holds only its method.",
    },
    Field {
        name: "properties",
        kind: Kind::Document,
        required: true,
        summary: "The HTTP status as a reason phrase in statusCode, and the request's sequence in requestSequence.",
    },
];

/// The operations the monitor declares.
pub(crate) fn operations() -> Vec<Operation> {
    vec![Operation {
        id: ACTIVITY_LOG,
        summary: "List the Resource Manager writes as Microsoft.Insights Activity Log events, oldest first.",
        noun: "monitor activity-log",
        verb: "list",
        method: Method::GET,
        path: "/monitor/activity-log",
        input: &[
            SUBSCRIPTION_ID,
            RESOURCE_GROUP_NAME,
            SINCE,
            UNTIL,
            AFTER,
            LIMIT,
        ],
        output: Output::List(EVENT),
    }]
}

impl Monitor {
    /// Runs the management operation `call` names.
    pub(crate) fn run(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        match call.operation {
            ACTIVITY_LOG => self.list_events(call),
            other => Err(ManagementError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "ProviderError",
                format!(
                    "The monitor doesn't declare the operation '{other}'. This is a bug in the monitor; report it with the command you ran."
                ),
            )),
        }
    }

    fn list_events(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let filter = ActivityFilter {
            subscription_id: call.text(SUBSCRIPTION_ID.name).map(str::to_owned),
            resource_group: call.text(RESOURCE_GROUP_NAME.name).map(str::to_owned),
            since: time(call, &SINCE)?,
            until: time(call, &UNTIL)?,
        };
        let listing = self.activity_log(&filter, page(call)?);
        Ok(Reply::List(
            listing
                .events
                .into_iter()
                .filter_map(|event| match event {
                    Value::Object(fields) => Some(record(fields)),
                    _ => None,
                })
                .collect(),
        ))
    }
}

fn record(fields: Map<String, Value>) -> Record {
    Record {
        fields,
        version: None,
    }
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
