//! The Activity Log: a read-only projection of the Resource Manager writes the monitor observes.
//!
//! Each eligible write with a recorded outcome becomes one `EventData` object in the shape that
//! `GET /subscriptions/{subscriptionId}/providers/Microsoft.Insights/eventtypes/management/values`
//! returns (`specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/
//! activityLogs_API.json`, operation `ActivityLogs_List`). The projection holds only what an
//! [`Entry`] holds, so an event has no caller, claims, authorization, tenant, or client address.

use std::time::SystemTime;

use std::num::NonZeroUsize;

use azure_double_guid::Guid;
use azure_double_provider::Host;
use azure_double_provider::http::StatusCode;
use serde_json::{Value, json};

use crate::entry::Entry;
use crate::filter::Page;
use crate::instant::instant;

/// Which events to keep. Each field that is set narrows the list; an event must match every one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityFilter {
    /// Only events in this subscription, compared ignoring ASCII letter case.
    pub subscription_id: Option<String>,
    /// Only events in this resource group, compared ignoring ASCII letter case.
    pub resource_group: Option<String>,
    /// Only events at or after this service time.
    pub since: Option<SystemTime>,
    /// Only events at or before this service time.
    pub until: Option<SystemTime>,
}

/// One page of Activity Log events.
#[derive(Debug, Clone, Default)]
pub struct ActivityListing {
    /// The events on this page, oldest first, each an `EventData` object.
    pub events: Vec<Value>,
    /// The cursor for the next page, or `None` when no matching event can be listed now. To poll
    /// again after a publication gap, use the last event's sequence (or the same cursor if empty).
    pub next: Option<u64>,
}

/// What a write changed, read from its path.
#[derive(Debug, PartialEq, Eq)]
struct Target<'a> {
    subscription_id: &'a str,
    resource_group: Option<&'a str>,
    /// The resource ID with `subscriptions`, `resourceGroups` and `providers` in their canonical
    /// letter case.
    resource_id: String,
    provider: String,
    /// The provider and each type in the chain, such as `Microsoft.Storage/storageAccounts`.
    resource_type: String,
}

/// Reads a resource ID from `path`: a resource group, or a resource under a subscription, with
/// any number of child types and extension resources. Returns `None` for any other path.
fn target(path: &str) -> Option<Target<'_>> {
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    let segments: Vec<&str> = trimmed.strip_prefix('/')?.split('/').collect();
    if segments.len() < 4 || segments.iter().any(|segment| segment.is_empty()) {
        return None;
    }
    if !segments[0].eq_ignore_ascii_case("subscriptions") {
        return None;
    }
    let subscription_id = segments[1];
    let in_group = segments[2].eq_ignore_ascii_case("resourceGroups");
    if !in_group && !segments[2].eq_ignore_ascii_case("providers") {
        return None;
    }
    let resource_group = in_group.then(|| segments[3]);

    if in_group && segments.len() == 4 {
        return Some(Target {
            subscription_id,
            resource_group,
            resource_id: canonical(&segments),
            provider: "Microsoft.Resources".to_owned(),
            resource_type: "Microsoft.Resources/subscriptions/resourceGroups".to_owned(),
        });
    }

    // The resource is named after the last `providers` segment that leaves a namespace and at
    // least one type and name pair, so an extension resource names itself and not its parent.
    let start = if in_group { 4 } else { 2 };
    let provider_at = (start..segments.len())
        .rev()
        .filter(|&at| segments[at].eq_ignore_ascii_case("providers"))
        .find(|&at| {
            let after_namespace = segments.len().saturating_sub(at + 2);
            at + 1 < segments.len() && after_namespace >= 2 && after_namespace.is_multiple_of(2)
        })?;
    // Anything between the scope and the first `providers` segment is not a resource ID.
    if provider_at != start && !segments[start].eq_ignore_ascii_case("providers") {
        return None;
    }
    let provider = segments[provider_at + 1];
    let mut resource_type = provider.to_owned();
    for type_name in segments[provider_at + 2..].iter().step_by(2) {
        resource_type.push('/');
        resource_type.push_str(type_name);
    }
    Some(Target {
        subscription_id,
        resource_group,
        resource_id: canonical(&segments),
        provider: provider.to_owned(),
        resource_type,
    })
}

/// `segments` as a resource ID, with the fixed words in the letter case Resource Manager returns.
fn canonical(segments: &[&str]) -> String {
    let mut id = String::new();
    for (at, segment) in segments.iter().enumerate() {
        id.push('/');
        let fixed = if at == 0 {
            Some("subscriptions")
        } else if at == 2 && segment.eq_ignore_ascii_case("resourceGroups") {
            Some("resourceGroups")
        } else if segment.eq_ignore_ascii_case("providers")
            && segments.get(at + 1).is_some_and(|next| next.contains('.'))
        {
            Some("providers")
        } else {
            None
        };
        id.push_str(fixed.unwrap_or(segment));
    }
    id
}

/// The operation verb a method writes with, or `None` for a method that doesn't write.
fn verb(method: &str) -> Option<&'static str> {
    match method {
        "PUT" | "PATCH" => Some("write"),
        "DELETE" => Some("delete"),
        _ => None,
    }
}

/// The first sequence after `after` that a recorder of `capacity` slots, holding the requests
/// with `sequences`, doesn't yet settle, or `None` when no sequence follows `after`.
///
/// A recorder claims a sequence before it publishes the request, so a later request can be held
/// while an earlier one isn't yet. A reader that moved past the later one would never see the
/// earlier one, so it reads only the sequences before this one.
pub fn first_unpublished(
    sequences: impl IntoIterator<Item = u64>,
    capacity: NonZeroUsize,
    after: u64,
) -> Option<u64> {
    let span = capacity.get() as u64;
    let slot = |sequence| usize::try_from(sequence % span).unwrap_or_default();
    let mut published = vec![0; capacity.get()];
    for sequence in sequences {
        published[slot(sequence)] = sequence;
    }

    // Visit the first sequence after the cursor for each slot. A slot's observed entry settles
    // its own sequence and every older sequence in that slot: a delayed writer cannot replace it.
    // An entry in a different slot says nothing about whether an earlier reservation can publish.
    (1..=span)
        .filter_map(|step| after.checked_add(step))
        .filter_map(|candidate| {
            let seen = published[slot(candidate)];
            if seen >= candidate {
                seen.checked_add(span)
            } else {
                Some(candidate)
            }
        })
        .min()
}

/// One page of events from the settled prefix of `entries`, oldest first.
pub(crate) fn list(
    entries: Vec<Entry>,
    capacity: NonZeroUsize,
    filter: &ActivityFilter,
    page: Page,
) -> ActivityListing {
    let limit = page.limit.max(1);
    let pending = first_unpublished(entries.iter().map(Entry::sequence), capacity, page.after);
    let mut events = Vec::new();
    let mut last = None;
    let mut more = false;
    for entry in entries {
        if pending.is_some_and(|sequence| entry.sequence() >= sequence) {
            break;
        }
        // An accepted write has no recorded final result, so the request log keeps it but the
        // Activity Log omits it.
        if entry.sequence() <= page.after
            || entry.host() != Host::ResourceManager
            || verb(entry.method()).is_none()
            || matches!(entry.answered_by(), Some("unrouted" | "misdirected"))
        {
            continue;
        }
        let Some((target, status)) = target(entry.path()).zip(entry.status()) else {
            continue;
        };
        if status == StatusCode::ACCEPTED || !matches(filter, &entry, &target) {
            continue;
        }
        if events.len() == limit {
            more = true;
            break;
        }
        last = Some(entry.sequence());
        events.push(event(&entry, &target, status));
    }
    ActivityListing {
        events,
        next: more.then_some(last).flatten(),
    }
}

fn matches(filter: &ActivityFilter, entry: &Entry, target: &Target<'_>) -> bool {
    filter
        .subscription_id
        .as_deref()
        .is_none_or(|wanted| target.subscription_id.eq_ignore_ascii_case(wanted))
        && filter.resource_group.as_deref().is_none_or(|wanted| {
            target
                .resource_group
                .is_some_and(|group| group.eq_ignore_ascii_case(wanted))
        })
        && filter.since.is_none_or(|since| entry.at() >= since)
        && filter.until.is_none_or(|until| entry.at() <= until)
}

/// The fixed part of an event's `eventDataId`, which ends in the entry's sequence.
const EVENT_DATA_ID: u128 = 0x0000_0000_0000_4000_8000_0000_0000_0000;
/// The fixed part of the correlation ID of an event whose response carried none.
const FALLBACK_CORRELATION_ID: u128 = 0x0000_0000_0000_4000_a000_0000_0000_0000;

/// The GUID `prefix` with its last 12 digits replaced by the low 48 bits of `sequence`.
fn sequence_guid(prefix: u128, sequence: u64) -> String {
    Guid::from_u128(prefix | u128::from(sequence & 0xFFFF_FFFF_FFFF)).to_string()
}

/// The `EventData` object for `entry`, a write to `target` that ended in `status`.
fn event(entry: &Entry, target: &Target<'_>, status: StatusCode) -> Value {
    let verb = verb(entry.method()).unwrap_or("write");
    let operation = format!("{}/{verb}", target.resource_type);
    let succeeded = status.as_u16() < 400;
    let outcome = if succeeded { "Succeeded" } else { "Failed" };
    let reason = status.canonical_reason();
    let sub_status =
        reason.map_or_else(|| status.as_u16().to_string(), |text| text.replace(' ', ""));
    let sub_status_text = reason.map_or_else(
        || format!("HTTP Status Code: {}", status.as_u16()),
        |text| format!("{text} (HTTP Status Code: {})", status.as_u16()),
    );
    let event_data_id = sequence_guid(EVENT_DATA_ID, entry.sequence());
    let correlation_id = entry
        .correlation_id()
        .unwrap_or_else(|| sequence_guid(FALLBACK_CORRELATION_ID, entry.sequence()));
    let (timestamp, ticks) = instant(entry.at());

    let mut event = json!({
        "id": format!("{}/events/{event_data_id}/ticks/{ticks}", target.resource_id),
        "eventDataId": event_data_id,
        "correlationId": correlation_id,
        "operationId": correlation_id,
        "eventName": { "value": "EndRequest", "localizedValue": "End request" },
        "category": localizable("Administrative"),
        "level": if succeeded { "Informational" } else { "Error" },
        "status": localizable(outcome),
        "subStatus": { "value": sub_status, "localizedValue": sub_status_text },
        "operationName": localizable(&operation),
        "resourceProviderName": localizable(&target.provider),
        "resourceType": localizable(&target.resource_type),
        "resourceId": target.resource_id,
        "subscriptionId": target.subscription_id,
        "httpRequest": { "method": entry.method() },
        "properties": {
            "statusCode": sub_status,
            "requestSequence": entry.sequence().to_string(),
        },
        "eventTimestamp": timestamp,
        "submissionTimestamp": timestamp,
    });
    if let (Some(group), Some(object)) = (target.resource_group, event.as_object_mut()) {
        object.insert("resourceGroupName".to_owned(), Value::from(group));
    }
    event
}

fn localizable(text: &str) -> Value {
    json!({ "value": text, "localizedValue": text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_guids_end_in_the_low_48_bits_of_the_sequence() {
        for (sequence, event_data_id, correlation_id) in [
            (
                1,
                "00000000-0000-4000-8000-000000000001",
                "00000000-0000-4000-a000-000000000001",
            ),
            (
                0xabc_def0,
                "00000000-0000-4000-8000-00000abcdef0",
                "00000000-0000-4000-a000-00000abcdef0",
            ),
            (
                0xFFFF_FFFF_FFFF,
                "00000000-0000-4000-8000-ffffffffffff",
                "00000000-0000-4000-a000-ffffffffffff",
            ),
            (
                0x1_0000_0000_002a,
                "00000000-0000-4000-8000-00000000002a",
                "00000000-0000-4000-a000-00000000002a",
            ),
        ] {
            assert_eq!(sequence_guid(EVENT_DATA_ID, sequence), event_data_id);
            assert_eq!(
                sequence_guid(FALLBACK_CORRELATION_ID, sequence),
                correlation_id
            );
        }
    }
}
