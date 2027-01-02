//! Deterministic interleavings of secret writes. Each test runs one operation and, at a chosen
//! point where the store lets two writes interleave, runs a competing operation to completion on
//! the same thread, then lets the first operation finish. The store's yield point marks those
//! points: before a write reads the current state, and again before it publishes the next state.
//! No thread, sleep or lock decides the order.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_provider::http::{Method, Request, StatusCode};
use azure_double_provider::{Bytes, Call, Gate, Origins, Response};
use azure_double_state::Store;
use serde_json::{Value, json};

use crate::{KeyVault, SecretState};

/// Where a competing operation runs: before the interrupted write reads the state it checks, or
/// after it checks and before it publishes.
const POINTS: [usize; 2] = [1, 2];

/// An operation that runs to completion inside another one's yield point.
type Competing = Box<dyn FnOnce()>;

thread_local! {
    /// The yield point the competing operation runs at, counted from 1, and the operation.
    static INTERRUPT: RefCell<Option<(usize, Competing)>> = const { RefCell::new(None) };
    static YIELDS: Cell<usize> = const { Cell::new(0) };
}

/// The vault's yield point: runs the competing operation once, at the chosen yield.
fn interrupt() {
    let count = YIELDS.with(|yields| {
        yields.set(yields.get() + 1);
        yields.get()
    });
    let due = INTERRUPT.with(|interrupt| {
        let mut interrupt = interrupt.borrow_mut();
        match interrupt.as_ref() {
            Some((at, _)) if *at == count => interrupt.take().map(|(_, competing)| competing),
            _ => None,
        }
    });
    if let Some(competing) = due {
        competing();
    }
}

/// The instant the vault's service clock stays stopped at, 2026-01-01T00:00:00Z, so no timestamp reads host time.
const INSTANT: Duration = Duration::from_hours(490_896);

fn vault() -> Rc<KeyVault> {
    let clock = ServiceClock::new();
    clock
        .set(UNIX_EPOCH + INSTANT, None)
        .expect("a new clock has no version to mismatch");
    clock
        .stop(None)
        .expect("a new clock has no version to mismatch");
    let mut vault = KeyVault::with_clock(Arc::new(Directory::new()), clock);
    vault.secrets = Store::with_yield_point(interrupt);
    Rc::new(vault)
}

/// Runs `operation`, and `competing` at the operation's `at`-th yield, and returns the
/// operation's response. Fails if the competing operation never ran.
fn interleave(
    at: usize,
    operation: impl FnOnce() -> Response,
    competing: impl FnOnce() + 'static,
) -> Response {
    YIELDS.with(|yields| yields.set(0));
    INTERRUPT.with(|interrupt| *interrupt.borrow_mut() = Some((at, Box::new(competing))));
    let response = operation();
    let ran = INTERRUPT.with(|interrupt| interrupt.borrow_mut().take().is_none());
    assert!(ran, "the competing operation runs at yield {at}");
    response
}

/// Runs one operation of `route` on `name` with `body`, as the router would after authorizing it.
fn run(
    vault: &KeyVault,
    route: &'static str,
    name: &str,
    version: Option<&str>,
    body: &Value,
) -> Response {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("/secrets/{name}?api-version=7.5"))
        .body(Bytes::from(body.to_string()))
        .expect("a request");
    let params = [("name", name.to_owned())];
    let origins = Origins::default();
    let gate = Gate::standard();
    let call = Call::new(route, &params, &request, &origins, &gate);
    let configuration = vault.settings().unwrap_or_default();
    match route {
        "set-secret" => super::set(vault, &call, &configuration, name),
        "update-secret" => super::update(vault, &call, &configuration, name, version),
        "delete-secret" => super::delete(vault, &call, &configuration, name),
        "recover-secret" => super::recover(vault, &call, &configuration, name),
        "purge-secret" => super::purge(vault, &configuration, name),
        _ => unreachable!("a store route"),
    }
}

fn set(vault: &KeyVault, value: &str) -> Response {
    run(vault, "set-secret", "raced", None, &json!({"value": value}))
}

fn body(response: &Response) -> Value {
    serde_json::from_slice(response.body()).unwrap_or(Value::Null)
}

/// The version a response's `id` ends with.
fn version(response: &Response) -> String {
    assert_eq!(response.status(), StatusCode::OK, "{}", body(response));
    let id = body(response)["id"].as_str().expect("an id").to_owned();
    id.rsplit('/').next().expect("a version").to_owned()
}

/// The stored record for the secret: whether it is deleted, and its versions in order.
fn record(vault: &KeyVault) -> Option<(bool, Vec<String>)> {
    vault.secrets.get("raced").map(|entry| {
        let (deleted, secret) = match &*entry.value {
            SecretState::Live(secret) => (false, secret),
            SecretState::Deleted(deleted) => (true, &deleted.secret),
            SecretState::Certificate => panic!("no certificate has the name"),
        };
        let versions = secret
            .versions
            .iter()
            .map(|item| item.version.clone())
            .collect();
        (deleted, versions)
    })
}

/// Two sets of one secret both keep the version they acknowledged.
#[test]
fn concurrent_sets_keep_every_acknowledged_version() {
    for at in POINTS {
        let vault = vault();
        let first = version(&set(&vault, "first"));
        let competitor = Rc::clone(&vault);
        let acknowledged = Rc::new(RefCell::new(String::new()));
        let competing = Rc::clone(&acknowledged);
        let interrupted = interleave(
            at,
            || set(&vault, "interrupted"),
            move || *competing.borrow_mut() = version(&set(&competitor, "competing")),
        );
        let interrupted = version(&interrupted);
        let competing = acknowledged.borrow().clone();
        assert_eq!(
            record(&vault),
            Some((false, vec![first, competing, interrupted])),
            "yield {at}"
        );
    }
}

/// An update and a set of one secret both take effect.
#[test]
fn an_update_racing_a_set_keeps_both() {
    for at in POINTS {
        let vault = vault();
        let first = version(&set(&vault, "first"));
        let competitor = Rc::clone(&vault);
        let acknowledged = Rc::new(RefCell::new(String::new()));
        let competing = Rc::clone(&acknowledged);
        let updated = interleave(
            at,
            || {
                run(
                    &vault,
                    "update-secret",
                    "raced",
                    Some(&first),
                    &json!({"contentType": "text/plain"}),
                )
            },
            move || *competing.borrow_mut() = version(&set(&competitor, "competing")),
        );
        assert_eq!(
            updated.status(),
            StatusCode::OK,
            "yield {at}: {}",
            body(&updated)
        );
        let competing = acknowledged.borrow().clone();
        assert_eq!(
            record(&vault),
            Some((false, vec![first.clone(), competing])),
            "yield {at}"
        );
        let SecretState::Live(secret) = &*vault.secrets.get("raced").expect("a secret").value
        else {
            panic!("the secret is live");
        };
        assert_eq!(
            secret.versions[0].content_type.as_deref(),
            Some("text/plain"),
            "yield {at}"
        );
    }
}

/// A delete that loses a race with a set deletes the set's version too, and recovery brings
/// every acknowledged version back, with the set's as the latest.
#[test]
fn a_delete_racing_a_set_then_recovery_keeps_the_latest_version() {
    for at in POINTS {
        let vault = vault();
        let first = version(&set(&vault, "first"));
        let competitor = Rc::clone(&vault);
        let acknowledged = Rc::new(RefCell::new(String::new()));
        let competing = Rc::clone(&acknowledged);
        let deleted = interleave(
            at,
            || run(&vault, "delete-secret", "raced", None, &json!({})),
            move || *competing.borrow_mut() = version(&set(&competitor, "competing")),
        );
        let competing = acknowledged.borrow().clone();
        assert_eq!(version(&deleted), competing, "yield {at}");
        assert_eq!(
            record(&vault),
            Some((true, vec![first.clone(), competing.clone()])),
            "yield {at}"
        );
        let recovered = run(&vault, "recover-secret", "raced", None, &json!({}));
        assert_eq!(version(&recovered), competing, "yield {at}");
        assert_eq!(
            record(&vault),
            Some((false, vec![first, competing])),
            "yield {at}"
        );
    }
}

/// A set that loses a race with a delete is refused, and the deleted record keeps the versions
/// acknowledged before it.
#[test]
fn a_set_racing_a_delete_is_refused_and_changes_nothing() {
    for at in POINTS {
        let vault = vault();
        let first = version(&set(&vault, "first"));
        let competitor = Rc::clone(&vault);
        let refused = interleave(
            at,
            || set(&vault, "interrupted"),
            move || {
                let deleted = run(&competitor, "delete-secret", "raced", None, &json!({}));
                assert_eq!(deleted.status(), StatusCode::OK);
            },
        );
        assert_eq!(
            refused.status(),
            StatusCode::CONFLICT,
            "yield {at}: {}",
            body(&refused)
        );
        assert_eq!(record(&vault), Some((true, vec![first])), "yield {at}");
    }
}

/// A recovery that loses a race with another recovery is refused as a conflict with the live
/// secret, and the live record keeps every version.
#[test]
fn interleaved_recoveries_recover_once() {
    for at in POINTS {
        let vault = vault();
        let first = version(&set(&vault, "first"));
        let second = version(&set(&vault, "second"));
        run(&vault, "delete-secret", "raced", None, &json!({}));
        let competitor = Rc::clone(&vault);
        let refused = interleave(
            at,
            || run(&vault, "recover-secret", "raced", None, &json!({})),
            move || {
                let recovered = run(&competitor, "recover-secret", "raced", None, &json!({}));
                assert_eq!(recovered.status(), StatusCode::OK);
            },
        );
        assert_eq!(
            refused.status(),
            StatusCode::CONFLICT,
            "yield {at}: {}",
            body(&refused)
        );
        assert_eq!(
            record(&vault),
            Some((false, vec![first, second])),
            "yield {at}"
        );
    }
}

/// A recovery that loses a race with a purge finds nothing to recover, and the purge stands.
#[test]
fn a_recovery_racing_a_purge_finds_nothing() {
    for at in POINTS {
        let vault = vault();
        version(&set(&vault, "first"));
        run(&vault, "delete-secret", "raced", None, &json!({}));
        let competitor = Rc::clone(&vault);
        let missing = interleave(
            at,
            || run(&vault, "recover-secret", "raced", None, &json!({})),
            move || {
                let purged = run(&competitor, "purge-secret", "raced", None, &json!({}));
                assert_eq!(purged.status(), StatusCode::NO_CONTENT);
            },
        );
        assert_eq!(
            missing.status(),
            StatusCode::NOT_FOUND,
            "yield {at}: {}",
            body(&missing)
        );
        assert_eq!(record(&vault), None, "yield {at}");
    }
}

/// A delete racing a recovery of the record it read retries on the recovered record, so the
/// secret ends deleted with every version, including one set after the recovery.
#[test]
fn a_delete_racing_a_recovery_deletes_the_recovered_record() {
    for at in POINTS {
        let vault = vault();
        let first = version(&set(&vault, "first"));
        let competitor = Rc::clone(&vault);
        let acknowledged = Rc::new(RefCell::new(String::new()));
        let newer = Rc::clone(&acknowledged);
        // The delete reads the live record; before it publishes, a second delete, a recovery and
        // a set run, so the record it read is gone and a live record with a newer version stands
        // in its place. Publishing the record it read would drop that version.
        let deleted = interleave(
            at,
            || run(&vault, "delete-secret", "raced", None, &json!({})),
            move || {
                for route in ["delete-secret", "recover-secret"] {
                    let response = run(&competitor, route, "raced", None, &json!({}));
                    assert_eq!(response.status(), StatusCode::OK, "{route}");
                }
                *newer.borrow_mut() = version(&set(&competitor, "newer"));
            },
        );
        let newer = acknowledged.borrow().clone();
        assert_eq!(version(&deleted), newer, "yield {at}");
        assert_eq!(
            record(&vault),
            Some((true, vec![first, newer])),
            "yield {at}"
        );
    }
}
