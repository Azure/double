//! The service clock's management operations: `azure-double time show`, `set`, `stop`, `run`, and
//! `synchronize`, and the `/api/management/time` routes.
//!
//! Every Azure Double instance has one service clock, which the host shares with every provider
//! it serves, so the clock is built in rather than declared by a provider. A test controls it to
//! reproduce expiry without waiting. The operations and modes are the ones
//! [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md#clock-operations)
//! defines.
//!
//! The clock is one item that always exists, so a change applies without `If-Match`. A change
//! that sends `If-Match` applies only at that version, so two harnesses that share an instance can
//! check that neither changed the clock behind the other's back.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::{ClockMode, ServiceClock, ServiceReading, StaleClock};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::{Map, Value};

use crate::utc;

const SHOW: &str = "time-show";
const SET: &str = "time-set";
const STOP: &str = "time-stop";
const RUN: &str = "time-run";
const SYNCHRONIZE: &str = "time-synchronize";

const INSTANT: Field = Field {
    name: "instant",
    kind: Kind::Text,
    required: true,
    summary: "The service instant in UTC, such as 2030-01-02T03:04:05Z, with up to three fraction digits.",
};

const MODE: Field = Field {
    name: "mode",
    kind: Kind::Text,
    required: true,
    summary: "systemSynchronized follows the host; overriddenRunning advances from a set instant; overriddenStopped stays at one instant.",
};

const CLOCK: &[Field] = &[INSTANT, MODE];

/// The service clock's management operations.
#[derive(Debug)]
pub(crate) struct Time {
    clock: ServiceClock,
}

impl Time {
    pub(crate) fn new(clock: ServiceClock) -> Self {
        Self { clock }
    }
}

impl Provider for Time {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// The clock declares no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        let change = |id, verb, summary, path| Operation {
            id,
            summary,
            noun: "time",
            verb,
            method: Method::POST,
            path,
            input: &[],
            output: Output::Item(CLOCK),
        };
        vec![
            Operation {
                id: SHOW,
                summary: "Show the service time and whether it follows the host, runs from a set instant, or is stopped.",
                noun: "time",
                verb: "show",
                method: Method::GET,
                path: "/time",
                input: &[],
                output: Output::Item(CLOCK),
            },
            Operation {
                id: SET,
                summary: "Set the service time, earlier or later, and keep the clock running or stopped.",
                noun: "time",
                verb: "set",
                method: Method::PUT,
                path: "/time",
                input: &[INSTANT],
                output: Output::Item(CLOCK),
            },
            change(
                STOP,
                "stop",
                "Stop the service time at its current instant.",
                "/time/stop",
            ),
            change(
                RUN,
                "run",
                "Resume a stopped service time from where it stopped.",
                "/time/run",
            ),
            change(
                SYNCHRONIZE,
                "synchronize",
                "Make the service time follow the host's time again, running.",
                "/time/synchronize",
            ),
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let changed = match call.operation {
            SHOW => Ok(self.clock.read()),
            SET => {
                let instant = instant(call.text(INSTANT.name).unwrap_or_default())?;
                self.clock.set(instant, call.if_match)
            }
            STOP => self.clock.stop(call.if_match),
            RUN => self.clock.run(call.if_match),
            // SYNCHRONIZE, the only other operation.
            _ => self.clock.synchronize(call.if_match),
        };
        changed
            .map(|reading| Reply::Item(record(reading)))
            .map_err(|StaleClock { current }| {
                ManagementError::stale("The service clock", call.if_match, Some(current))
            })
    }
}

/// Reads an instant written `YYYY-MM-DDTHH:MM:SS[.fff]Z`, from 1970-01-01T00:00:00Z through
/// 9999-12-31T23:59:59.999Z. A fraction past the millisecond is refused rather than cut, so the
/// clock is set to exactly the instant given.
fn instant(text: &str) -> Result<SystemTime, ManagementError> {
    let fraction_digits = text
        .strip_suffix('Z')
        .and_then(|time| time.split_once('.'))
        .map_or(0, |(_, fraction)| fraction.len());
    (fraction_digits <= 3)
        .then(|| utc::parse_millis(text))
        .flatten()
        .map(|millis| UNIX_EPOCH + Duration::from_millis(millis))
        .ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "The instant '{text}' isn't a UTC time Azure Double can set. Write it as YYYY-MM-DDTHH:MM:SSZ with up to three fraction digits, from 1970-01-01T00:00:00Z through 9999-12-31T23:59:59.999Z, such as 2030-01-02T03:04:05Z."
            ))
        })
}

fn record(reading: ServiceReading) -> Record {
    let millis = reading
        .reading
        .instant
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    let mode = match reading.reading.mode {
        ClockMode::SystemSynchronized => "systemSynchronized",
        ClockMode::OverriddenRunning => "overriddenRunning",
        ClockMode::OverriddenStopped => "overriddenStopped",
    };
    let mut fields = Map::new();
    fields.insert(
        INSTANT.name.to_owned(),
        Value::from(utc::format_millis(millis)),
    );
    fields.insert(MODE.name.to_owned(), Value::from(mode));
    Record {
        fields,
        version: Some(reading.version),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instants_are_read_to_the_millisecond() {
        let read = instant("2030-01-02T03:04:05.678Z").expect("a UTC instant");
        assert_eq!(
            read.duration_since(UNIX_EPOCH).expect("after 1970"),
            Duration::from_millis(1_893_553_445_678)
        );
        instant("2030-01-02T03:04:05+00:00").expect_err("an offset is refused");
    }
}
