//! Runs `azure-double start` and controls its service clock the way a test harness does, with the
//! `azure-double time` commands and the `/api/management/time` routes.
//!
//! The operations and their modes are the ones
//! [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md#clock-operations)
//! defines: the clock follows the host until a test sets or stops it, and Synchronize makes it
//! follow the host again. Every provider reads the one clock, so a fault rule's Microsoft Graph
//! throttling error is dated in service time.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "support/instance.rs"]
#[expect(dead_code, reason = "these tests use only part of the instance helper")]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use instance::Instance;
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// An instant no host running these tests is set to.
const SELECTED: &str = "2030-01-02T03:04:05Z";
const SELECTED_MILLIS: &str = "2030-01-02T03:04:05.000Z";

/// The host's time, read by the test rather than the server, so the server's answer can be
/// bracketed. Tests read the host clock directly because they check the server against it.
#[expect(
    clippy::disallowed_methods,
    reason = "the test checks the server's clock against the host's"
)]
fn host_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the host is after 1970")
        .as_secs()
}

/// The seconds since 1970 of an instant written `YYYY-MM-DDTHH:MM:SS.fffZ`.
fn seconds(instant: &Value) -> u64 {
    let text = instant
        .as_str()
        .unwrap_or_else(|| panic!("an instant: {instant}"));
    let (date, time) = text.split_once('T').expect("a date and a time");
    let mut date = date
        .split('-')
        .map(|part| part.parse::<i64>().expect("a number"));
    let (year, month, day) = (
        date.next().expect("a year"),
        date.next().expect("a month"),
        date.next().expect("a day"),
    );
    let mut time = time
        .trim_end_matches('Z')
        .split([':', '.'])
        .map(|part| part.parse::<i64>().expect("a number"));
    let (hour, minute, second) = (
        time.next().expect("hours"),
        time.next().expect("minutes"),
        time.next().expect("seconds"),
    );
    // Howard Hinnant's days_from_civil.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).expect("after 1970")
}

/// The milliseconds since 1970 of an instant written `YYYY-MM-DDTHH:MM:SS.fffZ`.
fn millis(instant: &Value) -> u64 {
    let fraction = instant
        .as_str()
        .and_then(|text| text.trim_end_matches('Z').rsplit_once('.'))
        .and_then(|(_, fraction)| fraction.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("an instant with milliseconds: {instant}"));
    seconds(instant) * 1000 + fraction
}

/// Checks that `time show` reports a later instant than `reading` within 20 reads 50 milliseconds
/// apart, so a running clock advances after the command that started it answered.
fn assert_advances(server: &Instance, reading: &Value) {
    for _ in 0..20 {
        let shown = server.run_json(&["time", "show"]);
        assert_eq!(shown["mode"], reading["mode"], "{shown}");
        if millis(&shown["instant"]) > millis(&reading["instant"]) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the clock did not advance from {reading} in 20 reads");
}

/// Checks that `clock` follows the host: synchronized, and within the seconds bracketing a read.
fn assert_follows_host(clock: &Value, before: u64, after: u64) {
    assert_eq!(clock["mode"], "systemSynchronized", "{clock}");
    let instant = seconds(&clock["instant"]);
    assert!(
        (before..=after).contains(&instant),
        "{clock} is not between {before} and {after}"
    );
}

#[test]
fn the_clock_follows_the_host_until_a_test_changes_it() {
    let server = Instance::start(BIN, &[]);
    let before = host_seconds();
    let answer = server.call("GET", "/api/management/time", None, None);
    let shown = server.run_json(&["time", "show"]);
    let after = host_seconds();
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert!(answer.header("etag").is_some(), "{}", answer.text());
    assert_follows_host(&answer.json(), before, after);
    assert_follows_host(&shown, before, after);
    assert_eq!(
        shown["etag"],
        answer.json()["etag"],
        "a read changes nothing"
    );
}

#[test]
fn stop_set_run_and_synchronize_from_the_command_line() {
    let server = Instance::start(BIN, &[]);

    let stopped = server.run_json(&["time", "stop"]);
    assert_eq!(stopped["mode"], "overriddenStopped", "{stopped}");

    let set = server.run_json(&["time", "set", "--instant", SELECTED]);
    assert_eq!(set["instant"], SELECTED_MILLIS, "{set}");
    assert_eq!(
        set["mode"], "overriddenStopped",
        "set keeps a stopped clock stopped"
    );
    std::thread::sleep(Duration::from_millis(1100));
    let still = server.run_json(&["time", "show"]);
    assert_eq!(
        still["instant"], SELECTED_MILLIS,
        "a stopped clock stays put"
    );

    let running = server.run_json(&["time", "run"]);
    assert_eq!(running["mode"], "overriddenRunning", "{running}");
    assert!(
        seconds(&running["instant"]) >= seconds(&set["instant"]),
        "{running}"
    );
    assert!(
        seconds(&running["instant"]) < seconds(&set["instant"]) + 60,
        "{running}"
    );
    assert_advances(&server, &running);

    let before = host_seconds();
    let synchronized = server.run_json(&["time", "synchronize"]);
    let after = host_seconds();
    assert_follows_host(&synchronized, before, after);
}

#[test]
fn the_management_api_has_the_same_operations() {
    let server = Instance::start(BIN, &[]);
    let body = format!(r#"{{"instant":"{SELECTED}"}}"#);
    let set = server.call("PUT", "/api/management/time", None, Some(&body));
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(
        set.json()["mode"],
        "overriddenRunning",
        "set keeps a running clock running"
    );
    assert!(seconds(&set.json()["instant"]) >= seconds(&Value::from(SELECTED_MILLIS)));

    for (path, mode) in [
        ("/api/management/time/stop", "overriddenStopped"),
        ("/api/management/time/run", "overriddenRunning"),
        ("/api/management/time/synchronize", "systemSynchronized"),
    ] {
        let answer = server.call("POST", path, None, Some("{}"));
        assert_eq!(answer.status, 200, "{path}: {}", answer.text());
        assert_eq!(answer.json()["mode"], mode, "{path}");
    }
}

/// Every provider reads the one clock: a fault rule dates Microsoft Graph's throttling error in
/// service time, and in host time again after Synchronize.
#[test]
fn providers_answer_in_service_time() {
    let server = Instance::start(BIN, &[]);
    server.run_json(&["time", "stop"]);
    server.run_json(&["time", "set", "--instant", SELECTED]);
    let rule = server.run(&[
        "fault",
        "set",
        "--name",
        "users",
        "--path",
        "/v1.0/users",
        "--count",
        "2",
    ]);
    assert_eq!(
        rule.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&rule.stderr)
    );

    let graph = server.port("graph");
    let throttled = instance::send(
        graph,
        "GET",
        "/v1.0/users",
        &[("Accept", "application/json")],
        b"",
    );
    assert_eq!(throttled.status, 429, "{}", throttled.text());
    assert_eq!(
        throttled.json()["error"]["innerError"]["date"],
        "2030-01-02T03:04:05"
    );

    server.run_json(&["time", "synchronize"]);
    let before = host_seconds();
    let throttled = instance::send(
        graph,
        "GET",
        "/v1.0/users",
        &[("Accept", "application/json")],
        b"",
    );
    let after = host_seconds();
    let date = format!(
        "{}.000Z",
        throttled.json()["error"]["innerError"]["date"]
            .as_str()
            .expect("a date")
    );
    let dated = seconds(&Value::from(date));
    assert!(
        (before..=after).contains(&dated),
        "{dated} is not between {before} and {after}"
    );
}

#[test]
fn an_instant_that_is_not_utc_is_refused() {
    let server = Instance::start(BIN, &[]);
    for instant in [
        "tomorrow",
        "2030-01-02T03:04:05+01:00",
        "1969-12-31T23:59:59Z",
        "2030-02-30T00:00:00Z",
    ] {
        let body = format!(r#"{{"instant":"{instant}"}}"#);
        let answer = server.call("PUT", "/api/management/time", None, Some(&body));
        assert_eq!(answer.status, 400, "{instant}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{instant}");
    }
    let shown = server.run_json(&["time", "show"]);
    assert_eq!(
        shown["mode"], "systemSynchronized",
        "a refused set changes nothing"
    );
}

/// `set` takes at most three fraction digits, so it never drops part of the instant it's given.
/// The earliest and latest instants it takes are set exactly.
#[test]
fn an_instant_finer_than_a_millisecond_is_refused() {
    let server = Instance::start(BIN, &[]);
    server.run_json(&["time", "stop"]);
    let stopped = server.run_json(&["time", "show"]);

    for instant in ["2030-01-02T03:04:05.1234Z", "10000-01-01T00:00:00Z"] {
        let body = format!(r#"{{"instant":"{instant}"}}"#);
        let answer = server.call("PUT", "/api/management/time", None, Some(&body));
        assert_eq!(answer.status, 400, "{instant}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{instant}");
    }
    let output = server.run(&["time", "set", "--instant", "2030-01-02T03:04:05.0001Z"]);
    assert_ne!(
        output.status.code(),
        Some(0),
        "the command line refuses it too: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let shown = server.run_json(&["time", "show"]);
    assert_eq!(
        shown["instant"], stopped["instant"],
        "the clock is unchanged"
    );
    assert_eq!(shown["etag"], stopped["etag"]);

    for (instant, set) in [
        ("2030-01-02T03:04:05.123Z", "2030-01-02T03:04:05.123Z"),
        ("1970-01-01T00:00:00Z", "1970-01-01T00:00:00.000Z"),
        ("9999-12-31T23:59:59.999Z", "9999-12-31T23:59:59.999Z"),
    ] {
        let changed = server.run_json(&["time", "set", "--instant", instant]);
        assert_eq!(changed["instant"], set, "{instant}");
    }
}

/// A change can require the etag its caller last read, so two harnesses sharing an instance
/// don't overwrite each other's clock unknowingly.
#[test]
fn a_change_at_a_stale_etag_is_refused() {
    let server = Instance::start(BIN, &[]);
    let read = server.call("GET", "/api/management/time", None, None);
    let etag = read.header("etag").expect("an etag").to_owned();
    let stopped = server.call("POST", "/api/management/time/stop", Some(&etag), Some("{}"));
    assert_eq!(stopped.status, 200, "{}", stopped.text());

    let body = format!(r#"{{"instant":"{SELECTED}"}}"#);
    let stale = server.call("PUT", "/api/management/time", Some(&etag), Some(&body));
    assert_eq!(stale.status, 412, "{}", stale.text());
    let output = server.run(&[
        "time",
        "set",
        "--instant",
        SELECTED,
        "--if-match",
        etag.trim_matches('"'),
    ]);
    assert_ne!(
        output.status.code(),
        Some(0),
        "the command line refuses it too"
    );
    let shown = server.run_json(&["time", "show"]);
    assert_eq!(
        shown["instant"],
        stopped.json()["instant"],
        "the clock is unchanged"
    );
    assert_eq!(shown["etag"], stopped.json()["etag"]);
}
