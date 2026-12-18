//! Unit tests for the authorization point: what the standard authorizer returns, what a gate
//! remembers, and which principals are synthetic.

use std::sync::Arc;

use http::StatusCode;

use super::{
    Ask, Authorizer, Decision, Gate, Plane, Principal, Reason, Refusal, Stage, Standard, Verdict,
};
use crate::{Bytes, Call, Host, Origins, Request, Response};

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CALLER: &str = "33333333-3333-4333-8333-333333333333";

/// An authorizer that lets through every refusal that offers an identity, as the identity it
/// offers, and keeps every other verdict as it is. It stands in for a wrapper that overrides.
#[derive(Debug)]
struct Overrides;

impl Authorizer for Overrides {
    fn decide(&self, ask: Ask<'_>) -> Decision {
        match ask.verdict {
            Verdict::Refused(Refusal {
                stage,
                accept_all: Some(principal),
                ..
            }) => Decision::Allow {
                principal,
                reason: Reason::AcceptAll { overridden: stage },
            },
            verdict => Standard.decide(Ask { verdict, ..ask }),
        }
    }
}

fn request() -> Request {
    http::Request::builder()
        .uri("/secrets/s1")
        .body(Bytes::new())
        .expect("a valid request")
}

fn answer(status: StatusCode, challenge: &str) -> Response {
    http::Response::builder()
        .status(status)
        .header("www-authenticate", challenge)
        .body(Bytes::from_static(b"the provider's body"))
        .expect("a valid response")
}

fn refused(stage: Stage, accept_all: Option<Principal>) -> Verdict {
    let status = match stage {
        Stage::Authentication => StatusCode::UNAUTHORIZED,
        Stage::Authorization => StatusCode::FORBIDDEN,
    };
    Verdict::Refused(Refusal {
        response: answer(status, "Bearer resource=\"the-resource\""),
        stage,
        accept_all,
    })
}

fn caller() -> Principal {
    Principal::verified(CALLER.to_owned(), Some(TENANT.to_owned()))
}

fn ask(request: &Request, verdict: Verdict) -> Ask<'_> {
    Ask {
        plane: Plane::Data,
        host: Host::KeyVault,
        request,
        action: "set",
        scope: "/secrets/s1",
        verdict,
    }
}

/// Checks that `decision` denies with the provider's own answer, unchanged.
fn assert_denied_as(decision: Decision, status: StatusCode) {
    let Decision::Deny { response, reason } = decision else {
        panic!("the refusal is denied: {decision:?}");
    };
    assert!(matches!(reason, Reason::Provider), "{reason:?}");
    assert_eq!(response.status(), status);
    assert_eq!(
        response.headers()["www-authenticate"],
        "Bearer resource=\"the-resource\""
    );
    assert_eq!(response.body().as_ref(), b"the provider's body");
}

#[test]
fn the_standard_authorizer_allows_an_accepted_request_as_the_caller_the_provider_found() {
    let request = request();

    let decision = Standard.decide(ask(&request, Verdict::Accepted(caller())));

    let Decision::Allow { principal, reason } = decision else {
        panic!("the accepted request is allowed: {decision:?}");
    };
    assert_eq!(principal, caller());
    assert!(!principal.synthetic);
    assert!(matches!(reason, Reason::Provider), "{reason:?}");
}

#[test]
fn the_standard_authorizer_denies_a_refusal_with_the_providers_own_answer() {
    let request = request();

    for (stage, status) in [
        (Stage::Authentication, StatusCode::UNAUTHORIZED),
        (Stage::Authorization, StatusCode::FORBIDDEN),
    ] {
        assert_denied_as(Standard.decide(ask(&request, refused(stage, None))), status);
    }
}

#[test]
fn the_standard_authorizer_ignores_the_identity_a_refusal_offers() {
    let request = request();
    let offered = Principal::accept_all(Some(TENANT.to_owned()));

    let decision = Standard.decide(ask(&request, refused(Stage::Authorization, Some(offered))));

    assert_denied_as(decision, StatusCode::FORBIDDEN);
}

#[test]
fn a_gate_over_the_standard_authorizer_never_reports_an_override() {
    let request = request();
    let gate = Gate::standard();

    let allowed = gate.decide(ask(&request, Verdict::Accepted(caller())));
    assert!(matches!(allowed, Decision::Allow { .. }), "{allowed:?}");
    assert!(!gate.overridden());

    let offered = Principal::accept_all(None);
    let denied = gate.decide(ask(&request, refused(Stage::Authentication, Some(offered))));
    assert_denied_as(denied, StatusCode::UNAUTHORIZED);
    assert!(!gate.overridden());
}

#[test]
fn a_gate_reports_the_override_its_authorizer_made_and_its_clones_share_it() {
    let request = request();
    let gate = Gate::new(Arc::new(Overrides));
    let clone = gate.clone();
    let other = Gate::new(Arc::new(Overrides));

    let accepted = gate.decide(ask(&request, Verdict::Accepted(caller())));
    assert!(matches!(
        accepted,
        Decision::Allow {
            reason: Reason::Provider,
            ..
        }
    ));
    assert!(!gate.overridden(), "an accepted request is not an override");

    let offered = Principal::accept_all(Some(TENANT.to_owned()));
    let decision = clone.decide(ask(&request, refused(Stage::Authorization, Some(offered))));

    let Decision::Allow { principal, reason } = decision else {
        panic!("the override allows the request: {decision:?}");
    };
    assert!(principal.synthetic);
    assert!(
        matches!(
            reason,
            Reason::AcceptAll {
                overridden: Stage::Authorization
            }
        ),
        "{reason:?}"
    );
    assert!(gate.overridden(), "the clone's override is the gate's");
    assert!(clone.overridden());
    assert!(!other.overridden(), "another request's gate is untouched");
}

#[test]
fn a_refusal_that_offers_no_identity_stays_refused_under_an_overriding_authorizer() {
    let request = request();
    let gate = Gate::new(Arc::new(Overrides));

    let decision = gate.decide(ask(&request, refused(Stage::Authentication, None)));

    assert_denied_as(decision, StatusCode::UNAUTHORIZED);
    assert!(!gate.overridden());
}

#[test]
fn a_verified_principal_is_never_synthetic_whatever_its_object_id() {
    let accept_all = Principal::accept_all(None);

    let imitation = Principal::verified(accept_all.object_id.clone(), None);

    assert_eq!(imitation.object_id, accept_all.object_id);
    assert!(!imitation.synthetic);
    assert!(accept_all.synthetic);
    assert_ne!(imitation, accept_all);
}

#[test]
fn the_accept_all_principal_is_the_documented_synthetic_identity() {
    let principal = Principal::accept_all(Some(TENANT.to_owned()));

    assert_eq!(principal.object_id, "00000000-0000-0000-0000-00000000a11a");
    assert_eq!(principal.tenant_id.as_deref(), Some(TENANT));
    assert!(principal.synthetic);
    assert_eq!(Principal::accept_all(None).tenant_id, None);
}

#[test]
fn a_call_carries_its_parts_and_the_gate_it_is_given() {
    let request = request();
    let params = [("name", "s1".to_owned())];
    let origins = Origins::new(vec![(Host::KeyVault, "http://127.0.0.1:7404/".to_owned())]);
    let gate = Gate::new(Arc::new(Overrides));

    let call = Call::new("set-secret", &params, &request, &origins, &gate);

    assert_eq!(call.route, "set-secret");
    assert_eq!(call.param("name"), Some("s1"));
    assert_eq!(call.param("version"), None);
    assert_eq!(
        call.origins.get(Host::KeyVault),
        Some("http://127.0.0.1:7404/")
    );
    let offered = Principal::accept_all(None);
    let decision = call.gate.decide(ask(
        call.request,
        refused(Stage::Authorization, Some(offered)),
    ));
    assert!(matches!(decision, Decision::Allow { .. }), "{decision:?}");
    assert!(gate.overridden(), "the call holds the gate it was given");
}
