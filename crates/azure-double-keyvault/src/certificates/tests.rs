//! Deterministic interleavings of certificate writes, as in the secrets' tests: one operation runs,
//! and at a chosen yield point of a store a competing operation runs to completion on the same
//! thread. No thread, sleep or lock decides the order.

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

use super::{CertificateRoute as Route, CertificateState};
use crate::KeyVault;
use crate::keys::{self, KeyRoute};

/// The yields of a write to one store: before it reads the state it checks, and before it publishes.
const ONE_WRITE: [usize; 2] = [1, 2];

/// The yields of a new certificate, which writes to the keys, to the secrets and then to the
/// certificates.
const NEW_CERTIFICATE: [usize; 6] = [1, 2, 3, 4, 5, 6];

/// An operation that runs to completion inside another one's yield point.
type Competing = Box<dyn FnOnce()>;

thread_local! {
    /// The yield point the competing operation runs at, counted from 1, and the operation.
    static INTERRUPT: RefCell<Option<(usize, Competing)>> = const { RefCell::new(None) };
    static YIELDS: Cell<usize> = const { Cell::new(0) };
}

/// The stores' yield point: runs the competing operation once, at the chosen yield.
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
    vault.certificates = Store::with_yield_point(interrupt);
    vault.keys = Store::with_yield_point(interrupt);
    vault.secrets = Store::with_yield_point(interrupt);
    Rc::new(vault)
}

/// Runs `operation`, and `competing` at the operation's `at`-th yield, and returns both responses.
/// Fails if the competing operation never ran.
fn interleave(
    vault: &Rc<KeyVault>,
    at: usize,
    operation: impl FnOnce(&KeyVault) -> Response,
    competing: impl FnOnce(&KeyVault) -> Response + 'static,
) -> (Response, Response) {
    let answer = Rc::new(RefCell::new(None));
    let competitor = Rc::clone(vault);
    let slot = Rc::clone(&answer);
    YIELDS.with(|yields| yields.set(0));
    INTERRUPT.with(|interrupt| {
        *interrupt.borrow_mut() = Some((
            at,
            Box::new(move || *slot.borrow_mut() = Some(competing(&competitor))),
        ));
    });
    let response = operation(vault);
    INTERRUPT.with(|interrupt| interrupt.borrow_mut().take());
    let competed = answer
        .borrow_mut()
        .take()
        .unwrap_or_else(|| panic!("the competing operation runs at yield {at}"));
    (response, competed)
}

/// Calls `serve` with a request that has `body`, as the router would after authorizing it.
fn with_call(
    vault: &KeyVault,
    body: &Value,
    serve: impl FnOnce(&Call<'_>, &Value) -> Response,
) -> Response {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/certificates/raced?api-version=2025-07-01")
        .body(Bytes::from(body.to_string()))
        .expect("a request");
    let params = [("name", "raced".to_owned())];
    let origins = Origins::default();
    let gate = Gate::standard();
    let call = Call::new("raced", &params, &request, &origins, &gate);
    serve(&call, &vault.settings().unwrap_or_default())
}

fn run(vault: &KeyVault, route: Route<'_>, body: &Value) -> Response {
    with_call(vault, body, |call, configuration| {
        super::serve(vault, call, route, configuration)
    })
}

/// Creates the certificate with an elliptic curve key, which is quick to make.
fn create(vault: &KeyVault, issuer: &str) -> Response {
    let policy = json!({
        "issuer": {"name": issuer},
        "key_props": {"kty": "EC", "crv": "P-256"},
        "x509_props": {"subject": "CN=raced"},
    });
    run(
        vault,
        Route::Create { name: "raced" },
        &json!({"policy": policy}),
    )
}

fn get(vault: &KeyVault) -> Response {
    run(vault, Route::Get { name: "raced" }, &Value::Null)
}

/// A vault with the certificate, whose first version is issued.
fn issued() -> Rc<KeyVault> {
    let vault = vault();
    expect(&create(&vault, "Self"), StatusCode::ACCEPTED);
    expect(&get(&vault), StatusCode::OK);
    vault
}

fn body(response: &Response) -> Value {
    serde_json::from_slice(response.body()).unwrap_or(Value::Null)
}

#[track_caller]
fn expect(response: &Response, status: StatusCode) {
    assert_eq!(response.status(), status, "{}", body(response));
}

/// How many versions the live certificate has, or nothing without a live certificate.
fn versions(vault: &KeyVault) -> Option<usize> {
    let entry = vault.certificates.get("raced")?;
    match &*entry.value {
        CertificateState::Live(certificate) => Some(certificate.versions().count()),
        CertificateState::Deleted { .. } => None,
    }
}

/// Which stores hold the name: the keys, the secrets and the certificates.
fn held(vault: &KeyVault) -> [bool; 3] {
    [
        vault.keys.get("raced").is_some(),
        vault.secrets.get("raced").is_some(),
        vault.certificates.get("raced").is_some(),
    ]
}

/// One request wins a name that a certificate and a secret both ask for, and nothing of the other
/// one stays.
#[test]
fn a_secret_and_a_certificate_never_share_a_name() {
    for at in NEW_CERTIFICATE {
        let vault = vault();
        let (created, set) = interleave(
            &vault,
            at,
            |vault| create(vault, "Self"),
            |vault| {
                with_call(vault, &json!({"value": "text"}), |call, configuration| {
                    crate::store::set(vault, call, configuration, "raced")
                })
            },
        );
        if set.status() == StatusCode::OK {
            expect(&created, StatusCode::CONFLICT);
            assert_eq!(held(&vault), [false, true, false], "yield {at}");
        } else {
            // The name is reserved, and the certificate that manages it isn't stored yet.
            expect(&set, StatusCode::CONFLICT);
            expect(&created, StatusCode::ACCEPTED);
            assert_eq!(held(&vault), [true; 3], "yield {at}");
        }
    }
}

/// One request wins a name that a certificate and a key both ask for.
#[test]
fn a_key_and_a_certificate_never_share_a_name() {
    for at in NEW_CERTIFICATE {
        let vault = vault();
        let (created, key) = interleave(
            &vault,
            at,
            |vault| create(vault, "Self"),
            |vault| {
                let asked = json!({"kty": "EC", "crv": "P-256"});
                with_call(vault, &asked, |call, configuration| {
                    keys::serve(
                        vault,
                        call,
                        KeyRoute::Create { name: "raced" },
                        configuration,
                    )
                })
            },
        );
        if key.status() == StatusCode::OK {
            expect(&created, StatusCode::CONFLICT);
            assert_eq!(held(&vault), [true, false, false], "yield {at}");
        } else {
            // The name is reserved, and the certificate that manages it isn't stored yet.
            expect(&key, StatusCode::CONFLICT);
            expect(&created, StatusCode::ACCEPTED);
            assert_eq!(held(&vault), [true; 3], "yield {at}");
        }
    }
}

/// Two creates of one new name leave one certificate with one version in progress.
#[test]
fn one_of_two_first_creates_wins() {
    for at in NEW_CERTIFICATE {
        let vault = vault();
        let (first, second) = interleave(
            &vault,
            at,
            |vault| create(vault, "Unknown"),
            |vault| create(vault, "Unknown"),
        );
        let mut statuses = [first.status(), second.status()];
        statuses.sort();
        assert_eq!(
            statuses,
            [StatusCode::ACCEPTED, StatusCode::CONFLICT],
            "yield {at}"
        );
        assert_eq!(versions(&vault), Some(1), "yield {at}");
        assert_eq!(held(&vault), [true; 3], "yield {at}");
    }
}

/// An update of the tags and an update of `enabled` both take effect.
#[test]
fn two_updates_keep_both_changes() {
    for at in ONE_WRITE {
        let vault = issued();
        let (tagged, disabled) = interleave(
            &vault,
            at,
            |vault| {
                let tags = json!({"tags": {"team": "a"}});
                run(vault, Route::Update { name: "raced" }, &tags)
            },
            |vault| {
                let disabled = json!({"attributes": {"enabled": false}});
                run(vault, Route::Update { name: "raced" }, &disabled)
            },
        );
        expect(&tagged, StatusCode::OK);
        expect(&disabled, StatusCode::OK);
        let stored = body(&get(&vault));
        assert_eq!(stored["tags"], json!({"team": "a"}), "yield {at}");
        assert_eq!(stored["attributes"]["enabled"], false, "yield {at}");
    }
}

/// An update that a delete overtakes changes nothing and brings nothing back.
#[test]
fn an_update_never_revives_a_deleted_certificate() {
    for at in ONE_WRITE {
        let vault = issued();
        let (updated, deleted) = interleave(
            &vault,
            at,
            |vault| {
                let tags = json!({"tags": {"team": "a"}});
                run(vault, Route::Update { name: "raced" }, &tags)
            },
            |vault| run(vault, Route::Delete { name: "raced" }, &Value::Null),
        );
        expect(&deleted, StatusCode::OK);
        expect(&updated, StatusCode::NOT_FOUND);
        assert_eq!(versions(&vault), None, "yield {at}");
        assert_eq!(held(&vault), [true; 3], "yield {at}");
    }
}

/// A delete keeps the version that a create added before it.
#[test]
fn a_delete_keeps_a_version_created_meanwhile() {
    for at in ONE_WRITE {
        let vault = issued();
        let (deleted, created) = interleave(
            &vault,
            at,
            |vault| run(vault, Route::Delete { name: "raced" }, &Value::Null),
            |vault| create(vault, "Self"),
        );
        expect(&created, StatusCode::ACCEPTED);
        expect(&deleted, StatusCode::OK);
        expect(
            &run(&vault, Route::Recover { name: "raced" }, &Value::Null),
            StatusCode::OK,
        );
        assert_eq!(versions(&vault), Some(2), "yield {at}");
    }
}

/// A purge that a recover overtakes removes nothing, and the certificate keeps its name.
#[test]
fn a_purge_never_removes_a_recovered_certificate() {
    for at in ONE_WRITE {
        let vault = issued();
        expect(
            &run(&vault, Route::Delete { name: "raced" }, &Value::Null),
            StatusCode::OK,
        );
        let (purged, recovered) = interleave(
            &vault,
            at,
            |vault| run(vault, Route::Purge { name: "raced" }, &Value::Null),
            |vault| run(vault, Route::Recover { name: "raced" }, &Value::Null),
        );
        expect(&recovered, StatusCode::OK);
        expect(&purged, StatusCode::NOT_FOUND);
        assert_eq!(versions(&vault), Some(1), "yield {at}");
        assert_eq!(held(&vault), [true; 3], "yield {at}");
    }
}

/// A recover that a purge overtakes finds nothing, and the name is free again.
#[test]
fn a_recover_never_revives_a_purged_certificate() {
    for at in ONE_WRITE {
        let vault = issued();
        expect(
            &run(&vault, Route::Delete { name: "raced" }, &Value::Null),
            StatusCode::OK,
        );
        let (recovered, purged) = interleave(
            &vault,
            at,
            |vault| run(vault, Route::Recover { name: "raced" }, &Value::Null),
            |vault| run(vault, Route::Purge { name: "raced" }, &Value::Null),
        );
        expect(&purged, StatusCode::NO_CONTENT);
        expect(&recovered, StatusCode::NOT_FOUND);
        assert_eq!(held(&vault), [false; 3], "yield {at}");
    }
}

/// An operation that a cancellation overtakes stays cancelled, so a second one can start.
#[test]
fn a_cancelled_operation_stays_cancelled() {
    for at in ONE_WRITE {
        let vault = vault();
        expect(&create(&vault, "Unknown"), StatusCode::ACCEPTED);
        let cancel = json!({"cancellation_requested": true});
        expect(
            &run(&vault, Route::UpdateOperation { name: "raced" }, &cancel),
            StatusCode::OK,
        );
        let (read, created) = interleave(
            &vault,
            at,
            |vault| run(vault, Route::GetOperation { name: "raced" }, &Value::Null),
            |vault| create(vault, "Unknown"),
        );
        expect(&created, StatusCode::ACCEPTED);
        expect(&read, StatusCode::OK);
        assert_eq!(body(&read)["status"], "inProgress", "yield {at}");
        assert_eq!(body(&read)["request_id"], body(&created)["request_id"]);
        assert_eq!(versions(&vault), Some(2), "yield {at}");
    }
}
