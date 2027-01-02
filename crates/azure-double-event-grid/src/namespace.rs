//! The data plane of namespaces: publishing to a topic, and receiving and settling the events of
//! an event subscription.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Duration;

use azure_double_ambient::{Progress, ServiceClock};
use azure_double_directory::Directory;
use azure_double_provider::http::StatusCode;
use azure_double_provider::serde_json::{self, Value, json};
use azure_double_provider::{
    Ask, Call, Decision, Plane, Refusal, Response, Stage, Verdict, form, response,
};

use crate::arm::{Arm, Kind, Target, retention};
use crate::input::Delivery;
use crate::queue::{Queue, Settle};
use crate::routes::DataRoute;
use crate::wire::{self, Schema};

/// The version of the data plane that `Azure.Messaging.EventGrid.Namespaces` 1.1.0 sends.
const API_VERSION: &str = "2024-06-01";

/// The most events in one publish
/// (<https://learn.microsoft.com/azure/event-grid/quotas-limits#namespace-limits>).
const MAX_EVENTS: usize = 1_000;

const SEND: &str = "Microsoft.EventGrid/events/send/action";
const RECEIVE: &str = "Microsoft.EventGrid/events/receive/action";

/// The fields of a request's query.
type Query = HashMap<String, String>;

/// What a request asks of the topic or the subscription it names.
#[derive(Clone, Copy, Debug)]
enum Asked {
    Publish,
    Receive,
    Remove,
    Release,
}

/// Answers a request to a namespace topic or its event subscription.
pub(crate) fn handle(
    call: &Call<'_>,
    route: DataRoute<'_>,
    arm: &Arm,
    directory: &Directory,
    clock: &ServiceClock,
) -> Response {
    let (asked, target) = asked(route);
    let query = form::fields(call.request.uri().query().unwrap_or_default());
    if query.get("api-version").map(String::as_str) != Some(API_VERSION) {
        return wire::bad_request(&format!(
            "Azure Double serves Event Grid namespaces at api-version={API_VERSION}."
        ));
    }
    if let Some(refused) = refusal(call, asked, &target, directory, clock) {
        return refused;
    }
    let missing = || {
        wire::error(
            StatusCode::NOT_FOUND,
            "NotFound",
            &format!("No resource has the ID {}.", target.id),
        )
    };
    let Some(resource) = arm.find(&target) else {
        return missing();
    };
    let now = clock.progress();
    let answer = match (asked, resource.kind) {
        (Asked::Publish, Kind::NamespaceTopic { days }) => publish(
            call,
            &arm.subscriptions(&resource.id),
            retention(days),
            &now,
        ),
        (Asked::Receive, Kind::Subscription { delivery, queue }) => {
            receive(&query, &delivery, &queue, &now)
        }
        (Asked::Remove | Asked::Release, Kind::Subscription { queue, .. }) => {
            settle(call, asked, &query, &queue, &now)
        }
        _ => Err(missing()),
    };
    answer.map_or_else(
        |refused| refused,
        |body| response::json(StatusCode::OK, &body),
    )
}

/// What `route` asks, and the ID it asks it of.
fn asked(route: DataRoute<'_>) -> (Asked, Target) {
    match route {
        DataRoute::Publish {
            subscriptionId,
            resourceGroupName,
            namespaceName,
            topicName,
        }
        | DataRoute::PublishBatch {
            subscriptionId,
            resourceGroupName,
            namespaceName,
            topicName,
        } => (
            Asked::Publish,
            Target::namespace_topic(subscriptionId, resourceGroupName, namespaceName, topicName),
        ),
        DataRoute::Receive {
            subscriptionId,
            resourceGroupName,
            namespaceName,
            topicName,
            eventSubscriptionName,
        } => (
            Asked::Receive,
            Target::subscription(
                subscriptionId,
                resourceGroupName,
                namespaceName,
                topicName,
                eventSubscriptionName,
            ),
        ),
        DataRoute::Acknowledge {
            subscriptionId,
            resourceGroupName,
            namespaceName,
            topicName,
            eventSubscriptionName,
        }
        // A rejected event goes to the dead-letter destination, and is dropped without one, which
        // the service doesn't let a subscription have.
        | DataRoute::Reject {
            subscriptionId,
            resourceGroupName,
            namespaceName,
            topicName,
            eventSubscriptionName,
        } => (
            Asked::Remove,
            Target::subscription(
                subscriptionId,
                resourceGroupName,
                namespaceName,
                topicName,
                eventSubscriptionName,
            ),
        ),
        DataRoute::Release {
            subscriptionId,
            resourceGroupName,
            namespaceName,
            topicName,
            eventSubscriptionName,
        } => (
            Asked::Release,
            Target::subscription(
                subscriptionId,
                resourceGroupName,
                namespaceName,
                topicName,
                eventSubscriptionName,
            ),
        ),
    }
}

/// Gives each of the topic's `subscriptions` the events in the body. An event stays for `kept`, or
/// for the subscription's shorter lifetime.
fn publish(
    call: &Call<'_>,
    subscriptions: &[(Delivery, Arc<Queue>)],
    kept: Duration,
    now: &Progress,
) -> Result<Value, Response> {
    let events: Vec<Arc<Value>> = wire::events(call, Schema::CloudEvent, MAX_EVENTS)?
        .into_iter()
        .map(Arc::new)
        .collect();
    for (delivery, queue) in subscriptions {
        let lifetime = delivery
            .lifetime
            .as_ref()
            .map_or(kept, |(_, time)| kept.min(*time));
        for event in &events {
            queue.add(Arc::clone(event), lifetime, now);
        }
    }
    Ok(json!({}))
}

/// Locks and returns the events that are ready. It answers at once, so `maxWaitTime` is only
/// checked.
fn receive(
    query: &Query,
    delivery: &Delivery,
    queue: &Queue,
    now: &Progress,
) -> Result<Value, Response> {
    let count = number(query, "maxEvents", 1, &(1..=100))?;
    number(query, "maxWaitTime", 60, &(10..=120))?;
    let received = queue
        .receive(count, delivery.lock, delivery.most, now)
        .map_err(|problem| wire::internal(&problem))?;
    let value: Vec<Value> = received
        .iter()
        .map(|taken| {
            json!({
                "brokerProperties": {
                    "lockToken": taken.token,
                    "deliveryCount": taken.deliveries,
                },
                "event": &*taken.event,
            })
        })
        .collect();
    Ok(json!({"value": value}))
}

/// Removes or releases the events whose lock tokens the body has.
fn settle(
    call: &Call<'_>,
    asked: Asked,
    query: &Query,
    queue: &Queue,
    now: &Progress,
) -> Result<Value, Response> {
    let settle = settlement(asked, query)?;
    let tokens = lock_tokens(call)?;
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let (succeeded, failed) = queue.settle(&tokens, settle, now);
    let failed: Vec<Value> = failed
        .into_iter()
        .map(|token| {
            json!({
                "lockToken": token,
                "error": {
                    "code": "BadToken",
                    "message": "The lock token isn't valid, or its lock ended.",
                },
            })
        })
        .collect();
    Ok(json!({"failedLockTokens": failed, "succeededLockTokens": succeeded}))
}

/// The refusal of a caller without a Microsoft Entra ID token for Event Grid, or of one that the
/// gate denies.
fn refusal(
    call: &Call<'_>,
    asked: Asked,
    target: &Target,
    directory: &Directory,
    clock: &ServiceClock,
) -> Option<Response> {
    let verdict = match wire::bearer(call, directory, clock) {
        Some(principal) => Verdict::Accepted(principal),
        None => Verdict::Refused(Refusal {
            response: wire::error(
                StatusCode::UNAUTHORIZED,
                "Unauthorized",
                "The request needs a Microsoft Entra ID token for Event Grid in its Authorization header.",
            ),
            stage: Stage::Authentication,
            accept_all: None,
        }),
    };
    let decision = call.gate.decide(Ask {
        plane: Plane::Data,
        host: crate::HOST,
        request: call.request,
        action: match asked {
            Asked::Publish => SEND,
            Asked::Receive | Asked::Remove | Asked::Release => RECEIVE,
        },
        scope: &target.id,
        verdict,
    });
    match decision {
        Decision::Deny { response, .. } => Some(response),
        Decision::Allow { .. } => None,
    }
}

/// The number that the query gives `name`, or `default` when it leaves it out.
fn number(
    query: &Query,
    name: &str,
    default: usize,
    allowed: &RangeInclusive<usize>,
) -> Result<usize, Response> {
    let Some(text) = query.get(name) else {
        return Ok(default);
    };
    text.parse()
        .ok()
        .filter(|number| allowed.contains(number))
        .ok_or_else(|| {
            wire::bad_request(&format!(
                "The {name} '{text}' isn't a whole number from {} to {}.",
                allowed.start(),
                allowed.end()
            ))
        })
}

/// What a settling request does, with the delay that a release asks for.
fn settlement(asked: Asked, query: &Query) -> Result<Settle, Response> {
    if !matches!(asked, Asked::Release) {
        return Ok(Settle::Remove);
    }
    let delay = query
        .get("releaseDelayInSeconds")
        .map_or("0", String::as_str);
    ["0", "10", "60", "600", "3600"]
        .contains(&delay)
        .then(|| delay.parse().ok())
        .flatten()
        .map(|seconds| Settle::Release(Duration::from_secs(seconds)))
        .ok_or_else(|| {
            wire::bad_request(&format!(
                "The releaseDelayInSeconds '{delay}' isn't 0, 10, 60, 600 or 3600."
            ))
        })
}

/// The tokens in the body of a settling request.
fn lock_tokens(call: &Call<'_>) -> Result<Vec<String>, Response> {
    serde_json::from_slice::<Value>(call.request.body())
        .ok()
        .and_then(|body| {
            body["lockTokens"]
                .as_array()?
                .iter()
                .map(|token| token.as_str().map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| wire::bad_request("The body must have the array of strings lockTokens."))
}
