//! Alias record sets, which take their TTL and records from another resource, as
//! [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-alias) describes, and the operation
//! that lists the ones that reference a resource.
//!
//! The provider serves an alias of a record set of the same type in the same zone. A target's write
//! and its aliases' change are one conditional write of their zone, so no request sees one without
//! the other.

use std::collections::BTreeMap;

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Call, resources::decode};
use serde_json::{Map, Value, json};

use crate::records::{self, Kind, RecordSet, Refused};
use crate::{Answer, Dns, Zone};

/// The alias record sets that may reference one resource, as
/// [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-alias#capabilities) gives it.
const MAX_ALIASES: usize = 50;

/// The record set an alias record set references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Alias {
    /// The target's resource ID, as the request that created the alias sent it.
    pub(crate) id: String,
    /// The target's [`records::key`] in the zone.
    key: String,
}

/// The alias that the record set at `record`, of type `kind`, becomes in `zone` when its
/// `targetResource` is `id`, and its target's TTL, or what the provider doesn't implement about it.
pub(crate) fn resolve(
    zone: &Zone,
    record: &str,
    kind: Kind,
    id: &str,
) -> Result<(Alias, u64), &'static str> {
    if !matches!(kind, Kind::A | Kind::Aaaa | Kind::Cname) {
        return Err("an alias record set of a type other than A, AAAA or CNAME");
    }
    let found = target(&zone.id, id).and_then(|(target, key)| {
        let set = zone.records.get(&key)?;
        Some((target, key, set))
    });
    let Some((target, key, set)) = found else {
        return Err(
            "an alias record set whose target isn't an existing record set in its own zone",
        );
    };
    if target != kind {
        return Err("an alias record set whose target has another record type");
    }
    if key == record {
        return Err("an alias record set that references itself");
    }
    if set.alias.is_some() {
        return Err("an alias record set that references another alias record set");
    }
    if aliases(zone, record).next().is_some() {
        return Err("an alias record set that other alias record sets reference");
    }
    if aliases(zone, &key)
        .filter(|(alias, _)| *alias != record)
        .count()
        >= MAX_ALIASES
    {
        return Err("more than the 50 alias record sets Azure DNS takes for one resource");
    }
    let id = id.to_owned();
    Ok((Alias { id, key }, set.ttl))
}

/// The type and the [`records::key`] of the record set that the resource ID `id` names in the zone
/// whose resource ID is `zone`, compared without regard to ASCII case.
fn target(zone: &str, id: &str) -> Option<(Kind, String)> {
    let (start, rest) = id.split_at_checked(zone.len())?;
    let (kind, name) = rest.strip_prefix('/')?.split_once('/')?;
    let kind = Kind::of(kind).filter(|_| start.eq_ignore_ascii_case(zone))?;
    Some((kind, records::key(kind, name)))
}

/// The alias record sets in `zone` whose target is the record set at `key`.
fn aliases<'a>(zone: &'a Zone, key: &'a str) -> impl Iterator<Item = (&'a str, &'a RecordSet)> {
    zone.records
        .iter()
        .filter(move |(_, set)| set.alias.as_ref().is_some_and(|alias| alias.key == key))
        .map(|(alias, set)| (alias.as_str(), set))
}

/// Stores `set` at `record` in `zone`, and gives its TTL to the aliases that reference it.
pub(crate) fn store(zone: &mut Zone, record: &str, set: RecordSet) {
    for alias in referencing(zone, record) {
        alias.ttl = set.ttl;
    }
    zone.records.insert(record.to_owned(), set);
}

/// Removes the record set at `record` from `zone`. An alias that references it stays, with its
/// `ETag` and TTL but no target and no records, as the
/// [`TestAliasRecordSet`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestAliasRecordSet.json)
/// recording shows.
pub(crate) fn remove(zone: &mut Zone, record: &str) {
    for alias in referencing(zone, record) {
        alias.alias = None;
    }
    zone.records.remove(record);
}

/// The alias record sets in `zone` whose target is the record set at `key`, to change.
fn referencing<'a>(zone: &'a mut Zone, key: &'a str) -> impl Iterator<Item = &'a mut RecordSet> {
    zone.records
        .values_mut()
        .filter(move |set| set.alias.as_ref().is_some_and(|alias| alias.key == key))
}

impl Dns {
    /// `DnsResourceReference_GetByTargetResources`: for each resource ID the body names, in its
    /// order, the alias record sets in the subscription's zones that reference it.
    pub(crate) fn list_references(
        &self,
        call: &Call<'_>,
        subscription: &str,
    ) -> Result<Answer, Answer> {
        let ids = target_ids(call.request.body()).map_err(|refused| match refused {
            Refused::Malformed(message) => Answer::malformed(&message),
            Refused::Unsupported(what) => Answer::unsupported(&format!(
                "Azure Double doesn't implement a request for DNS resource references with {what}."
            )),
        })?;
        let mut found: BTreeMap<String, Vec<Value>> = ids
            .iter()
            .map(|id| (id.to_ascii_lowercase(), Vec::new()))
            .collect();
        let prefix = format!("{}/", decode(subscription).to_ascii_lowercase());
        let snapshot = self.zones.snapshot();
        for (_, entry) in snapshot
            .iter()
            .filter(|(key, entry)| key.starts_with(&prefix) && self.visible(&entry.value))
        {
            for set in entry.value.records.values() {
                if let Some(alias) = &set.alias
                    && let Some(sets) = found.get_mut(&alias.id.to_ascii_lowercase())
                {
                    sets.push(json!({ "id": set.id(&entry.value.id) }));
                }
            }
        }
        let references: Vec<Value> = ids
            .iter()
            .map(|id| {
                json!({
                    "dnsResources": found[&id.to_ascii_lowercase()],
                    "targetResource": { "id": id },
                })
            })
            .collect();
        Ok(Answer::json(
            StatusCode::OK,
            json!({ "properties": { "dnsResourceReferences": references } }),
        ))
    }
}

/// The resource IDs in a `DnsResourceReferenceRequest` body. A field the specification doesn't
/// define is unsupported.
fn target_ids(body: &[u8]) -> Result<Vec<String>, Refused> {
    let malformed = || {
        Refused::Malformed(
            "The request needs properties.targetResources, an array of objects that each have an id that isn't empty."
                .to_owned(),
        )
    };
    let body: Map<String, Value> = serde_json::from_slice(body).ok().ok_or_else(malformed)?;
    records::known(&body, &["properties"], "the field")?;
    let properties = body
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(malformed)?;
    records::known(properties, &["targetResources"], "the property")?;
    properties
        .get("targetResources")
        .and_then(Value::as_array)
        .ok_or_else(malformed)?
        .iter()
        .map(|target| {
            let target = target.as_object().ok_or_else(malformed)?;
            records::known(target, &["id"], "properties.targetResources with the field")?;
            target
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .ok_or_else(malformed)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Kind, target};

    #[test]
    fn a_target_is_a_record_set_id_in_the_zone_in_any_case() {
        let zone = "/subscriptions/s/resourceGroups/g/providers/Microsoft.Network/dnszones/a.b";
        let sent = "/SUBSCRIPTIONS/s/resourcegroups/G/providers/microsoft.network/dnsZones/A.b";
        assert_eq!(
            target(zone, &format!("{sent}/a/WWW")),
            Some((Kind::A, "A/www".to_owned()))
        );
        for other in [
            String::new(),
            zone.to_owned(),
            format!("{zone}/A"),
            format!("{zone}/DS/www"),
            format!("{zone}c/A/www"),
            zone.replace("a.b", "c.d") + "/A/www",
            "é".repeat(zone.len()),
        ] {
            assert_eq!(target(zone, &other), None, "{other}");
        }
    }
}
