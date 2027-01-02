//! The data plane of custom topics: a publish, and the check of who sends it.

use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_provider::http::StatusCode;
use azure_double_provider::http::header::HeaderValue;
use azure_double_provider::{
    Ask, Bytes, Call, Decision, Plane, Principal, Refusal, Response, Stage, Verdict, form,
};

use crate::arm::{Arm, Kind};
use crate::wire::Schema;
use crate::{signature, wire};

/// The version of the data plane that `Azure.Messaging.EventGrid` 5.0.0 sends.
const API_VERSION: &str = "2018-01-01";

/// The action that a publish needs.
const SEND: &str = "Microsoft.EventGrid/events/send/action";

/// The most events in one array (<https://learn.microsoft.com/azure/event-grid/quotas-limits>).
const MAX_EVENTS: usize = 5_000;

/// Answers a publish to a custom topic.
pub(crate) fn publish(
    call: &Call<'_>,
    arm: &Arm,
    directory: &Directory,
    clock: &ServiceClock,
) -> Response {
    let query = form::fields(call.request.uri().query().unwrap_or_default());
    if query.get("api-version").map(String::as_str) != Some(API_VERSION) {
        return wire::bad_request(&format!(
            "Azure Double serves custom topics at api-version={API_VERSION}."
        ));
    }
    let topic = query.get("topic").and_then(|id| arm.find_id(id));
    let Some((
        id,
        Kind::Topic {
            schema,
            keys,
            accepted,
            ..
        },
    )) = topic.map(|topic| (topic.id, topic.kind))
    else {
        return wire::error(
            StatusCode::NOT_FOUND,
            "NotFound",
            "No custom topic answers at this address. Send events to the endpoint that Topics_Get returns.",
        );
    };
    let verdict = match authenticate(call, &id, &keys, directory, clock) {
        Some(principal) => Verdict::Accepted(principal),
        None => Verdict::Refused(Refusal {
            response: wire::error(
                StatusCode::UNAUTHORIZED,
                "Unauthorized",
                "The request needs one of the topic's access keys in aeg-sas-key, a shared access signature made with one in aeg-sas-token, or a Microsoft Entra ID token for Event Grid.",
            ),
            stage: Stage::Authentication,
            accept_all: None,
        }),
    };
    if let Decision::Deny { response, .. } = call.gate.decide(Ask {
        plane: Plane::Data,
        host: crate::HOST,
        request: call.request,
        action: SEND,
        scope: &id,
        verdict,
    }) {
        return response;
    }
    let events = wire::events(call, schema, MAX_EVENTS).and_then(|mut events| {
        if schema == Schema::EventGrid {
            wire::stamp(&mut events, &id)?;
        }
        Ok(events)
    });
    match events {
        Ok(events) => accepted.add(events, clock.now()),
        Err(refused) => return refused,
    }
    let mut answer = Response::new(Bytes::new());
    answer.headers_mut().insert(
        "api-supported-versions",
        HeaderValue::from_static(API_VERSION),
    );
    answer
}

/// The caller of a request that carries one of the topic's `keys` in `aeg-sas-key`, a current
/// shared access signature made with one in `aeg-sas-token`, or a Microsoft Entra ID token for
/// Event Grid, the three forms `Azure.Messaging.EventGrid` 5.0.0 sends.
fn authenticate(
    call: &Call<'_>,
    id: &str,
    keys: &[String; 2],
    directory: &Directory,
    clock: &ServiceClock,
) -> Option<Principal> {
    let headers = call.request.headers();
    let held = if let Some(sent) = headers.get("aeg-sas-key") {
        keys.iter()
            .any(|key| signature::is_key(sent.as_bytes(), key))
    } else if let Some(token) = headers.get("aeg-sas-token") {
        let token = token.to_str().ok()?;
        keys.iter()
            .any(|key| signature::holds(token, key, id, clock.now()))
    } else {
        return wire::bearer(call, directory, clock);
    };
    held.then(|| Principal::verified(id.to_owned(), None))
}
