//! The record sets of a zone: their types, how a request body describes one, and the document
//! `RecordSets_Get` returns, as the `RecordSet` and `RecordSetProperties` definitions of the
//! 2018-05-01 specification give them.

use std::net::{Ipv4Addr, Ipv6Addr};

use serde_json::{Map, Value, json};

use crate::alias::Alias;

/// A record type in the specification's `RecordType` enum that the provider reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    A,
    Aaaa,
    Caa,
    Cname,
    Mx,
    Ns,
    Ptr,
    Soa,
    Srv,
    Txt,
}

impl Kind {
    /// Reads a `{recordType}` segment in any letter case.
    pub(crate) fn of(segment: &str) -> Option<Self> {
        Some(match segment.to_ascii_uppercase().as_str() {
            "A" => Self::A,
            "AAAA" => Self::Aaaa,
            "CAA" => Self::Caa,
            "CNAME" => Self::Cname,
            "MX" => Self::Mx,
            "NS" => Self::Ns,
            "PTR" => Self::Ptr,
            "SOA" => Self::Soa,
            "SRV" => Self::Srv,
            "TXT" => Self::Txt,
            _ => return None,
        })
    }

    /// The type as the specification's `RecordType` enum spells it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::Aaaa => "AAAA",
            Self::Caa => "CAA",
            Self::Cname => "CNAME",
            Self::Mx => "MX",
            Self::Ns => "NS",
            Self::Ptr => "PTR",
            Self::Soa => "SOA",
            Self::Srv => "SRV",
            Self::Txt => "TXT",
        }
    }

    /// The `RecordSetProperties` property that holds this type's records.
    pub(crate) fn property(self) -> &'static str {
        match self {
            Self::A => "ARecords",
            Self::Aaaa => "AAAARecords",
            Self::Caa => "caaRecords",
            Self::Cname => "CNAMERecord",
            Self::Mx => "MXRecords",
            Self::Ns => "NSRecords",
            Self::Ptr => "PTRRecords",
            Self::Soa => "SOARecord",
            Self::Srv => "SRVRecords",
            Self::Txt => "TXTRecords",
        }
    }

    /// The stored records of a record set of this type that has none. A CNAME record set holds one
    /// record instead of an array.
    pub(crate) fn no_records(self) -> Value {
        match self {
            Self::Cname => Value::Null,
            _ => json!([]),
        }
    }

    /// The actions that read, write and delete a record set of this type.
    pub(crate) fn actions(self) -> Actions {
        match self {
            Self::A => Actions {
                read: "Microsoft.Network/dnszones/A/read",
                write: "Microsoft.Network/dnszones/A/write",
                delete: "Microsoft.Network/dnszones/A/delete",
            },
            Self::Aaaa => Actions {
                read: "Microsoft.Network/dnszones/AAAA/read",
                write: "Microsoft.Network/dnszones/AAAA/write",
                delete: "Microsoft.Network/dnszones/AAAA/delete",
            },
            Self::Caa => Actions {
                read: "Microsoft.Network/dnszones/CAA/read",
                write: "Microsoft.Network/dnszones/CAA/write",
                delete: "Microsoft.Network/dnszones/CAA/delete",
            },
            Self::Cname => Actions {
                read: "Microsoft.Network/dnszones/CNAME/read",
                write: "Microsoft.Network/dnszones/CNAME/write",
                delete: "Microsoft.Network/dnszones/CNAME/delete",
            },
            Self::Mx => Actions {
                read: "Microsoft.Network/dnszones/MX/read",
                write: "Microsoft.Network/dnszones/MX/write",
                delete: "Microsoft.Network/dnszones/MX/delete",
            },
            Self::Ns => Actions {
                read: "Microsoft.Network/dnszones/NS/read",
                write: "Microsoft.Network/dnszones/NS/write",
                delete: "Microsoft.Network/dnszones/NS/delete",
            },
            Self::Ptr => Actions {
                read: "Microsoft.Network/dnszones/PTR/read",
                write: "Microsoft.Network/dnszones/PTR/write",
                delete: "Microsoft.Network/dnszones/PTR/delete",
            },
            Self::Soa => Actions {
                read: "Microsoft.Network/dnszones/SOA/read",
                write: "Microsoft.Network/dnszones/SOA/write",
                delete: "Microsoft.Network/dnszones/SOA/delete",
            },
            Self::Srv => Actions {
                read: "Microsoft.Network/dnszones/SRV/read",
                write: "Microsoft.Network/dnszones/SRV/write",
                delete: "Microsoft.Network/dnszones/SRV/delete",
            },
            Self::Txt => Actions {
                read: "Microsoft.Network/dnszones/TXT/read",
                write: "Microsoft.Network/dnszones/TXT/write",
                delete: "Microsoft.Network/dnszones/TXT/delete",
            },
        }
    }
}

/// The authorization actions of the requests for one record type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Actions {
    pub(crate) read: &'static str,
    pub(crate) write: &'static str,
    pub(crate) delete: &'static str,
}

impl Actions {
    /// The actions of a segment that names no type the provider serves, whose request the provider
    /// refuses after Resource Manager's checks.
    pub(crate) const ANY: Self = Self {
        read: "Microsoft.Network/dnszones/recordsets/read",
        write: "Microsoft.Network/dnszones/recordsets/write",
        delete: "Microsoft.Network/dnszones/recordsets/delete",
    };
}

/// The longest TTL, in seconds, that
/// [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-zones-records#time-to-live) gives.
/// The shortest is 1.
const MAX_TTL: u64 = 2_147_483_647;

/// The records of a record set, and the TXT records of a TXT record set, by the default quotas in
/// [Azure DNS limits](https://learn.microsoft.com/azure/azure-resource-manager/management/azure-subscription-service-limits#azure-dns-limits).
const MAX_RECORDS: usize = 20;
const MAX_TXT_RECORDS: usize = 400;

/// The characters of one TXT string, and of every string of a TXT record set together, as
/// [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-zones-records#txt-records) gives
/// them.
const MAX_TXT_STRING: usize = 255;
const MAX_TXT_TOTAL: usize = 4096;

/// The CAA tags that
/// [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-zones-records#caa-records) lists.
const CAA_TAGS: [&str; 3] = ["issue", "issuewild", "iodef"];

/// The whole numbers of an SOA record, each a 32-bit field in
/// [RFC 1035](https://www.rfc-editor.org/rfc/rfc1035#section-3.3.13).
const SOA_NUMBERS: [&str; 5] = [
    "serialNumber",
    "refreshTime",
    "retryTime",
    "expireTime",
    "minimumTTL",
];

/// The record properties of every type in `RecordSetProperties`, which a body for another type
/// must leave out or send empty.
const RECORD_PROPERTIES: [&str; 10] = [
    "ARecords",
    "AAAARecords",
    "MXRecords",
    "NSRecords",
    "PTRRecords",
    "SRVRecords",
    "TXTRecords",
    "CNAMERecord",
    "SOARecord",
    "caaRecords",
];

/// The writable properties of `RecordSetProperties` a body may send, beside the records of its
/// type. `fqdn` and `provisioningState` are read-only, and a body that sends them is ignored there.
const OTHER_PROPERTIES: [&str; 5] = [
    "metadata",
    "TTL",
    "fqdn",
    "provisioningState",
    "targetResource",
];

/// One record set: its type, its name as the request that created it sent it, its `ETag`, its TTL
/// and metadata, and its records or the record set it's an alias of. An alias stores its target's
/// TTL and no records.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecordSet {
    pub(crate) kind: Kind,
    pub(crate) name: String,
    pub(crate) etag: String,
    pub(crate) ttl: u64,
    pub(crate) metadata: Option<Value>,
    pub(crate) records: Value,
    pub(crate) alias: Option<Alias>,
}

/// The parts of a record set a request body sends: each is `None` when the body leaves it out.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Input {
    pub(crate) ttl: Option<u64>,
    pub(crate) metadata: Option<Value>,
    pub(crate) records: Option<Value>,
    /// The resource ID in `targetResource`, or an empty string for an empty `targetResource`.
    pub(crate) target: Option<String>,
}

impl Input {
    /// Whether the body sends at least one record.
    pub(crate) fn has_records(&self) -> bool {
        self.records.as_ref().is_some_and(|records| !empty(records))
    }
}

/// Why a body isn't a record set the provider stores: a body that isn't JSON or has a field of the
/// wrong type, or one that asks for something the provider doesn't do, named in a sentence.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    Malformed(String),
    Unsupported(String),
}

/// Reads a `RecordSet` body for a record set of type `kind`. Each property it sends is checked
/// against its definition in the specification; a property it leaves out is `None`. A whole number
/// outside its documented range is unsupported, and a value of another type is malformed.
pub(crate) fn input(kind: Kind, body: &[u8]) -> Result<Input, Refused> {
    let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(body) else {
        return Err(Refused::Malformed(
            "The request body must be a JSON record set.".to_owned(),
        ));
    };
    known(
        &body,
        &["id", "name", "type", "etag", "properties"],
        "the property",
    )?;
    let properties = match body.get("properties") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(properties)) => properties.clone(),
        Some(_) => {
            return Err(Refused::Malformed(
                "The record set's properties must be an object.".to_owned(),
            ));
        }
    };
    let mut input = Input::default();
    for (property, value) in &properties {
        if property == kind.property() {
            if !value.is_null() {
                input.records = Some(records(kind, value)?);
            }
        } else if RECORD_PROPERTIES.contains(&property.as_str()) {
            if !empty(value) {
                return Err(Refused::Unsupported(format!(
                    "properties.{property} in a {} record set",
                    kind.name()
                )));
            }
        } else if !value.is_null() && !OTHER_PROPERTIES.contains(&property.as_str()) {
            return Err(Refused::Unsupported(format!("properties.{property}")));
        }
    }
    match properties.get("TTL") {
        None | Some(Value::Null) => {}
        Some(ttl) => {
            if !whole(ttl) {
                return Err(Refused::Malformed(
                    "properties.TTL must be a whole number of seconds.".to_owned(),
                ));
            }
            let taken = ttl.as_u64().filter(|ttl| (1..=MAX_TTL).contains(ttl));
            input.ttl = Some(taken.ok_or_else(|| {
                Refused::Unsupported(format!(
                    "the TTL {ttl}, outside the 1 to {MAX_TTL} seconds Azure DNS takes"
                ))
            })?);
        }
    }
    match properties.get("metadata") {
        None | Some(Value::Null) => {}
        Some(Value::Object(metadata)) if metadata.values().all(Value::is_string) => {
            input.metadata = Some(Value::Object(metadata.clone()));
        }
        Some(_) => {
            return Err(Refused::Malformed(
                "properties.metadata must be an object of strings.".to_owned(),
            ));
        }
    }
    input.target = target(properties.get("targetResource"))?;
    Ok(input)
}

/// The resource ID in a `targetResource`, an empty string for an empty one, or `None` without one.
fn target(sent: Option<&Value>) -> Result<Option<String>, Refused> {
    let fields = match sent {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(fields)) => fields,
        Some(_) => {
            return Err(Refused::Malformed(
                "properties.targetResource must be an object.".to_owned(),
            ));
        }
    };
    known(fields, &["id"], "properties.targetResource with the field")?;
    match fields.get("id") {
        None | Some(Value::Null) => Ok(Some(String::new())),
        Some(Value::String(id)) if !id.is_empty() => Ok(Some(id.clone())),
        Some(_) => Err(Refused::Malformed(
            "properties.targetResource.id must be a string that isn't empty.".to_owned(),
        )),
    }
}

/// Refuses a field of `object` that isn't one of `names`, unless it's null. `place` says where the
/// field is, before its name.
pub(crate) fn known(
    object: &Map<String, Value>,
    names: &[&str],
    place: &str,
) -> Result<(), Refused> {
    object
        .iter()
        .find(|(name, value)| !value.is_null() && !names.contains(&name.as_str()))
        .map_or(Ok(()), |(name, _)| {
            Err(Refused::Unsupported(format!("{place} {name}")))
        })
}

/// Whether `value` is a whole number, negative or not.
fn whole(value: &Value) -> bool {
    value.is_i64() || value.is_u64()
}

/// Whether `value` holds nothing: `null`, an empty array or an empty object, as a released client
/// may send for a property it doesn't set.
fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.values().all(Value::is_null),
        _ => false,
    }
}

/// The refusal of a body whose records have a value of the wrong type.
fn malformed(kind: Kind, what: &str) -> Refused {
    Refused::Malformed(format!("properties.{}: {what}", kind.property()))
}

/// Refuses a record that isn't an object, or that has a field outside `names`.
fn only(kind: Kind, record: &Value, names: &[&str]) -> Result<(), Refused> {
    let fields = record
        .as_object()
        .ok_or_else(|| malformed(kind, "a record must be an object."))?;
    known(
        fields,
        names,
        &format!("{} with the field", kind.property()),
    )
}

/// The string a record has in its field `name`, which can't be empty.
fn text<'a>(kind: Kind, record: &'a Value, name: &str) -> Result<&'a str, Refused> {
    record[name]
        .as_str()
        .filter(|text| !text.is_empty())
        .ok_or_else(|| {
            malformed(
                kind,
                &format!("a record's {name} must be a string that isn't empty."),
            )
        })
}

/// The whole number from 0 to `most` a record has in its field `name`.
fn number(kind: Kind, record: &Value, name: &str, most: u32) -> Result<u64, Refused> {
    let sent = &record[name];
    if !whole(sent) {
        return Err(malformed(
            kind,
            &format!("a record's {name} must be a whole number."),
        ));
    }
    sent.as_u64()
        .filter(|number| *number <= u64::from(most))
        .ok_or_else(|| {
            Refused::Unsupported(format!(
                "the {} {name} {sent}, outside 0 to {most}",
                kind.name()
            ))
        })
}

/// Checks the records of a `kind` record set against the specification's definition of that type's
/// record, and returns them as stored.
///
/// A CNAME record set whose `cname` is empty has no record, as the
/// [`TestRecordSetCNAME`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetCNAME.json)
/// recording shows.
fn records(kind: Kind, value: &Value) -> Result<Value, Refused> {
    match kind {
        Kind::Cname => {
            only(kind, value, &["cname"])?;
            if value["cname"] == "" {
                return Ok(kind.no_records());
            }
            return Ok(json!({ "cname": text(kind, value, "cname")? }));
        }
        Kind::Soa => return soa(value),
        _ => {}
    }
    let items = value
        .as_array()
        .ok_or_else(|| malformed(kind, "the records must be an array."))?;
    let most = if kind == Kind::Txt {
        MAX_TXT_RECORDS
    } else {
        MAX_RECORDS
    };
    if items.len() > most {
        return Err(Refused::Unsupported(format!(
            "{} records, more than the {most} Azure DNS takes by default",
            items.len()
        )));
    }
    if kind == Kind::Txt {
        return txt(items);
    }
    items.iter().map(|item| record(kind, item)).collect()
}

/// One record of a type whose record set holds an array of them, TXT aside.
fn record(kind: Kind, item: &Value) -> Result<Value, Refused> {
    let port = u32::from(u16::MAX);
    Ok(match kind {
        Kind::A => {
            only(kind, item, &["ipv4Address"])?;
            let Ok(address) = text(kind, item, "ipv4Address")?.parse::<Ipv4Addr>() else {
                return Err(malformed(
                    kind,
                    "a record's ipv4Address must be an IPv4 address.",
                ));
            };
            json!({ "ipv4Address": address.to_string() })
        }
        Kind::Aaaa => {
            only(kind, item, &["ipv6Address"])?;
            let Ok(address) = text(kind, item, "ipv6Address")?.parse::<Ipv6Addr>() else {
                return Err(malformed(
                    kind,
                    "a record's ipv6Address must be an IPv6 address.",
                ));
            };
            json!({ "ipv6Address": address.to_string() })
        }
        Kind::Caa => {
            only(kind, item, &["flags", "tag", "value"])?;
            let tag = text(kind, item, "tag")?;
            if !CAA_TAGS.contains(&tag) {
                return Err(Refused::Unsupported(format!(
                    "the CAA tag '{tag}', which isn't issue, issuewild or iodef"
                )));
            }
            json!({
                "flags": number(kind, item, "flags", u32::from(u8::MAX))?,
                "tag": tag,
                "value": text(kind, item, "value")?,
            })
        }
        Kind::Mx => {
            only(kind, item, &["preference", "exchange"])?;
            json!({
                "preference": number(kind, item, "preference", port)?,
                "exchange": text(kind, item, "exchange")?,
            })
        }
        Kind::Ns => {
            only(kind, item, &["nsdname"])?;
            json!({ "nsdname": text(kind, item, "nsdname")? })
        }
        Kind::Ptr => {
            only(kind, item, &["ptrdname"])?;
            json!({ "ptrdname": text(kind, item, "ptrdname")? })
        }
        Kind::Srv => {
            only(kind, item, &["priority", "weight", "port", "target"])?;
            json!({
                "priority": number(kind, item, "priority", port)?,
                "weight": number(kind, item, "weight", port)?,
                "port": number(kind, item, "port", port)?,
                "target": text(kind, item, "target")?,
            })
        }
        Kind::Cname | Kind::Soa | Kind::Txt => unreachable!("read by records"),
    })
}

/// The records of a TXT record set, whose strings have a length limit each and together.
fn txt(items: &[Value]) -> Result<Value, Refused> {
    let mut total = 0;
    let mut stored = Vec::with_capacity(items.len());
    for item in items {
        only(Kind::Txt, item, &["value"])?;
        let values = item["value"]
            .as_array()
            .filter(|values| values.iter().all(Value::is_string))
            .ok_or_else(|| malformed(Kind::Txt, "a record's value must be an array of strings."))?;
        for length in values
            .iter()
            .filter_map(Value::as_str)
            .map(|value| value.chars().count())
        {
            total += length;
            if length > MAX_TXT_STRING || total > MAX_TXT_TOTAL {
                return Err(Refused::Unsupported(format!(
                    "TXT text longer than the {MAX_TXT_STRING} characters a string or the {MAX_TXT_TOTAL} characters a record set takes in Azure DNS"
                )));
            }
        }
        stored.push(json!({ "value": values }));
    }
    Ok(Value::Array(stored))
}

/// The record of an SOA record set.
///
/// No source shows what Azure DNS does with a field the body leaves out, so the body sends them
/// all. [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-zones-records#soa-records) says
/// that the mailbox name of `email` can't have a dot, escaped or not.
fn soa(record: &Value) -> Result<Value, Refused> {
    let kind = Kind::Soa;
    let names = ["host", "email"].into_iter().chain(SOA_NUMBERS);
    only(kind, record, &names.clone().collect::<Vec<_>>())?;
    if let Some(missing) = names.into_iter().find(|name| record[name].is_null()) {
        return Err(Refused::Unsupported(format!(
            "an SOARecord that leaves out {missing}"
        )));
    }
    let email = text(kind, record, "email")?;
    let dotted = email
        .split_once('@')
        .is_some_and(|(mailbox, _)| mailbox.contains('.'));
    if dotted || email.contains('\\') {
        return Err(Refused::Unsupported(
            "an SOARecord whose email has a backslash, or a dot before its @, which Azure DNS doesn't allow"
                .to_owned(),
        ));
    }
    let mut stored = Map::new();
    stored.insert("host".to_owned(), json!(text(kind, record, "host")?));
    stored.insert("email".to_owned(), json!(email));
    for name in SOA_NUMBERS {
        stored.insert(
            name.to_owned(),
            json!(number(kind, record, name, u32::MAX)?),
        );
    }
    Ok(Value::Object(stored))
}

/// Why the provider doesn't store `set` over `existing` in a zone whose assigned name servers are
/// `name_servers`, if it doesn't.
///
/// [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-zones-records#record-types) says
/// that the zone's own SOA record set is its only one and keeps its host, that the zone's own NS
/// record set keeps the assigned name servers, and that an NS record set can't be a wildcard. No
/// source gives the status and error code of Azure DNS's refusal.
pub(crate) fn refuse(
    set: &RecordSet,
    existing: Option<&RecordSet>,
    name_servers: &[String],
) -> Option<&'static str> {
    match set.kind {
        Kind::Soa if set.name != "@" => Some("an SOA record set at a name other than @"),
        Kind::Soa => existing
            .is_some_and(|existing| existing.records["host"] != set.records["host"])
            .then_some("a change to the SOA record's host"),
        Kind::Ns if set.name == "@" => {
            let kept = |server: &String| {
                set.records.as_array().is_some_and(|records| {
                    records.iter().any(|record| record["nsdname"] == *server)
                })
            };
            (!name_servers.iter().all(kept)).then_some(
                "the zone's NS record set without every name server assigned to the zone",
            )
        }
        Kind::Ns if set.name.split('.').next() == Some("*") => Some("a wildcard NS record set"),
        _ => None,
    }
}

impl RecordSet {
    /// The record set's `RecordSet` document in the zone whose resource ID is `zone_id` and whose
    /// name is `zone`.
    ///
    /// Every record set in Azure PowerShell's
    /// [recordings](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests)
    /// has a `targetResource`, which is empty unless the record set is an alias. An alias, and a
    /// CNAME record set without a record, leave out the property that holds their records.
    pub(crate) fn document(&self, zone_id: &str, zone: &str) -> Value {
        let fqdn = if self.name == "@" {
            format!("{zone}.")
        } else {
            format!("{}.{zone}.", self.name)
        };
        let mut properties = Map::new();
        if let Some(metadata) = &self.metadata {
            properties.insert("metadata".to_owned(), metadata.clone());
        }
        properties.insert("TTL".to_owned(), json!(self.ttl));
        properties.insert("fqdn".to_owned(), json!(fqdn));
        properties.insert("provisioningState".to_owned(), json!("Succeeded"));
        let target = self
            .alias
            .as_ref()
            .map_or_else(|| json!({}), |alias| json!({ "id": alias.id }));
        properties.insert("targetResource".to_owned(), target);
        if self.alias.is_none() && !self.records.is_null() {
            properties.insert(self.kind.property().to_owned(), self.records.clone());
        }
        json!({
            "id": self.id(zone_id),
            "name": self.name,
            "type": format!("Microsoft.Network/dnszones/{}", self.kind.name()),
            "etag": self.etag,
            "properties": properties,
        })
    }

    /// The record set's resource ID in the zone whose resource ID is `zone_id`.
    pub(crate) fn id(&self, zone_id: &str) -> String {
        format!("{zone_id}/{}/{}", self.kind.name(), self.name)
    }

    /// Whether this record set is named `name`, which DNS compares without regard to ASCII case.
    pub(crate) fn named(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
}

/// Whether `label` is 1 to 63 letters, digits, underscores and hyphens.
pub(crate) fn valid_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// Whether a request may create a record set named `name` in `zone`: `@` for the zone itself, or
/// labels that [`valid_label`] takes, where the first may be the wildcard `*`, as
/// [Microsoft Learn](https://learn.microsoft.com/azure/dns/dns-zones-records#wildcard-records)
/// describes. The name and the zone's name together fit the 253 characters of a DNS name.
pub(crate) fn valid_name(name: &str, zone: &str) -> bool {
    name == "@"
        || (name.len() + 1 + zone.len() <= 253
            && name
                .split('.')
                .enumerate()
                .all(|(position, label)| (position == 0 && label == "*") || valid_label(label)))
}

/// The key of a record set in its zone: its type and its name in lowercase.
pub(crate) fn key(kind: Kind, name: &str) -> String {
    format!("{}/{}", kind.name(), name.to_ascii_lowercase())
}

/// Whether `text` is a [`key`] that a record set in `zone` may have.
pub(crate) fn is_key(text: &str, zone: &str) -> bool {
    text.split_once('/').is_some_and(|(kind, name)| {
        Kind::of(kind).is_some_and(|kind| key(kind, name) == text) && valid_name(name, zone)
    })
}

/// The apex NS and SOA record sets a new zone holds, with the values the recorded
/// `DnsZoneTest/GetAllRecords` session shows Azure DNS giving them: NS with TTL 172800 and the
/// zone's name servers, and SOA with TTL 3600, the first name server as its host, and its email,
/// serial number and timers.
pub(crate) fn apex(name_servers: &[String], etags: [String; 2]) -> [RecordSet; 2] {
    let [ns, soa] = etags;
    let host = name_servers.first().cloned().unwrap_or_default();
    [
        RecordSet {
            kind: Kind::Ns,
            name: "@".to_owned(),
            etag: ns,
            ttl: 172_800,
            metadata: None,
            records: Value::Array(
                name_servers
                    .iter()
                    .map(|server| json!({ "nsdname": server }))
                    .collect(),
            ),
            alias: None,
        },
        RecordSet {
            kind: Kind::Soa,
            name: "@".to_owned(),
            etag: soa,
            ttl: 3600,
            metadata: None,
            records: json!({
                "host": host,
                "email": "azuredns-hostmaster.microsoft.com",
                "serialNumber": 1,
                "refreshTime": 3600,
                "retryTime": 300,
                "expireTime": 2_419_200,
                "minimumTTL": 300,
            }),
            alias: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Input, Kind, RecordSet, Refused, apex, input, refuse, valid_name};

    #[test]
    fn record_types_read_in_any_case() {
        assert_eq!(Kind::of("a"), Some(Kind::A));
        assert_eq!(Kind::of("Aaaa"), Some(Kind::Aaaa));
        assert_eq!(Kind::of("srv"), Some(Kind::Srv));
        assert_eq!(Kind::of("all"), None);
        assert_eq!(Kind::of("DS"), None);
    }

    #[test]
    fn a_body_gives_its_ttl_metadata_and_records() {
        let body = json!({"properties": {"TTL": 3600, "metadata": {"env": "test"},
            "ARecords": [{"ipv4Address": "192.0.2.1"}, {"ipv4Address": "192.0.2.2"}]}});
        assert_eq!(
            input(Kind::A, body.to_string().as_bytes()),
            Ok(Input {
                ttl: Some(3600),
                metadata: Some(json!({"env": "test"})),
                records: Some(json!([{"ipv4Address": "192.0.2.1"}, {"ipv4Address": "192.0.2.2"}])),
                target: None,
            })
        );
        let patch = json!({"properties": {"TTL": 7200}});
        assert_eq!(
            input(Kind::A, patch.to_string().as_bytes()),
            Ok(Input {
                ttl: Some(7200),
                ..Input::default()
            })
        );
    }

    #[test]
    fn a_body_with_another_types_records_or_a_bad_record_is_refused() {
        let other = json!({"properties": {"TTL": 60, "TXTRecords": [{"value": ["x"]}]}});
        assert!(matches!(
            input(Kind::A, other.to_string().as_bytes()),
            Err(Refused::Unsupported(_))
        ));
        let bad = json!({"properties": {"TTL": 60, "ARecords": [{"ipv4Address": "2001:db8::1"}]}});
        assert!(matches!(
            input(Kind::A, bad.to_string().as_bytes()),
            Err(Refused::Malformed(_))
        ));
        assert!(matches!(
            input(Kind::A, b"not json"),
            Err(Refused::Malformed(_))
        ));
    }

    /// Reads a record set of `kind` whose properties are `properties` and a TTL.
    fn read(kind: Kind, mut properties: Value) -> Result<Input, Refused> {
        properties["TTL"] = json!(60);
        input(
            kind,
            json!({ "properties": properties }).to_string().as_bytes(),
        )
    }

    #[test]
    fn a_field_the_provider_would_ignore_is_refused() {
        let unknown = [
            (Kind::A, json!({"tags": {}, "properties": {"TTL": 60}})),
            (
                Kind::A,
                json!({"properties": {"ARecords": [{"ipv4Address": "192.0.2.1", "weight": 1}]}}),
            ),
            (
                Kind::Cname,
                json!({"properties": {"CNAMERecord": {"cname": "a.example", "alias": "b"}}}),
            ),
            (
                Kind::Mx,
                json!({"properties": {"MXRecords": [{"preference": 1, "exchange": "a", "ttl": 1}]}}),
            ),
            (
                Kind::Txt,
                json!({"properties": {"TXTRecords": [{"value": ["a"], "text": "b"}]}}),
            ),
        ];
        for (kind, body) in unknown {
            assert!(
                matches!(
                    input(kind, body.to_string().as_bytes()),
                    Err(Refused::Unsupported(_))
                ),
                "{body}"
            );
        }
        let sent_back = json!({"id": "/x", "name": "www", "type": "x", "etag": "e", "tags": null,
            "properties": {"TTL": 60, "fqdn": "www.contoso.example.", "weight": null}});
        input(Kind::A, sent_back.to_string().as_bytes()).expect("accepted");
    }

    #[test]
    fn a_ttl_is_from_1_to_2147483647_seconds() {
        let ttl = |ttl: Value| {
            input(
                Kind::A,
                json!({"properties": {"TTL": ttl}}).to_string().as_bytes(),
            )
        };
        for taken in [1, 2_147_483_647] {
            assert_eq!(ttl(json!(taken)).expect("a TTL").ttl, Some(taken));
        }
        for refused in [json!(-1), json!(0), json!(2_147_483_648_u64)] {
            assert!(
                matches!(ttl(refused.clone()), Err(Refused::Unsupported(_))),
                "{refused}"
            );
        }
        for malformed in [json!("60"), json!(1.5), json!(true)] {
            assert!(
                matches!(ttl(malformed.clone()), Err(Refused::Malformed(_))),
                "{malformed}"
            );
        }
    }

    #[test]
    fn an_mx_preference_is_from_0_to_65535() {
        let preference = |preference: Value| {
            read(
                Kind::Mx,
                json!({"MXRecords": [{"preference": preference, "exchange": "mail.example"}]}),
            )
        };
        for taken in [0, 65_535] {
            preference(json!(taken)).expect("accepted");
        }
        for refused in [-1, 70_000] {
            assert!(
                matches!(preference(json!(refused)), Err(Refused::Unsupported(_))),
                "{refused}"
            );
        }
        for malformed in [Value::Null, json!("10"), json!(1.5)] {
            assert!(
                matches!(preference(malformed.clone()), Err(Refused::Malformed(_))),
                "{malformed}"
            );
        }
    }

    /// Checks that `kind` takes `records` and refuses it with its field `name` outside 0 to `most`
    /// or not a whole number, in the record `at` points to.
    fn bounded(kind: Kind, records: &Value, at: &str, most: u64) {
        let with = |value: Value| {
            let mut records = records.clone();
            *records.pointer_mut(at).expect("the field") = value;
            read(kind, json!({ kind.property(): records }))
        };
        for taken in [0, most] {
            with(json!(taken)).expect("accepted");
        }
        for refused in [json!(-1), json!(most + 1)] {
            assert!(
                matches!(with(refused.clone()), Err(Refused::Unsupported(_))),
                "{at} {refused}"
            );
        }
        for malformed in [json!("10"), json!(1.5), json!(true)] {
            assert!(
                matches!(with(malformed.clone()), Err(Refused::Malformed(_))),
                "{at} {malformed}"
            );
        }
    }

    #[test]
    fn numbers_of_caa_srv_and_soa_records_have_ranges() {
        let caa = json!([{"flags": 0, "tag": "issue", "value": "ca.example"}]);
        bounded(Kind::Caa, &caa, "/0/flags", 255);
        let srv = json!([{"priority": 1, "weight": 2, "port": 3, "target": "sip.example"}]);
        for name in ["priority", "weight", "port"] {
            bounded(Kind::Srv, &srv, &format!("/0/{name}"), 65_535);
        }
        let [_, soa] = zone_sets();
        for name in super::SOA_NUMBERS {
            bounded(
                Kind::Soa,
                &soa.records,
                &format!("/{name}"),
                u64::from(u32::MAX),
            );
        }
    }

    #[test]
    fn caa_records_take_the_tags_microsoft_learn_lists() {
        let tag = |tag: &str| {
            read(
                Kind::Caa,
                json!({"caaRecords": [{"flags": 0, "tag": tag, "value": "ca.example"}]}),
            )
        };
        for taken in ["issue", "issuewild", "iodef"] {
            tag(taken).expect("accepted");
        }
        assert!(matches!(tag("contactemail"), Err(Refused::Unsupported(_))));
        assert!(matches!(tag(""), Err(Refused::Malformed(_))));
    }

    #[test]
    fn names_in_records_cannot_be_empty_or_of_another_type() {
        for (kind, records) in [
            (Kind::Ns, json!([{"nsdname": ""}])),
            (Kind::Ptr, json!([{"ptrdname": 1}])),
            (Kind::Ptr, json!([{}])),
            (Kind::Ptr, json!(["host.example"])),
            (
                Kind::Srv,
                json!([{"priority": 1, "weight": 2, "port": 3, "target": null}]),
            ),
            (Kind::Caa, json!([{"flags": 0, "tag": "issue"}])),
            (Kind::Soa, json!([])),
        ] {
            assert!(
                matches!(
                    read(kind, json!({ kind.property(): records })),
                    Err(Refused::Malformed(_))
                ),
                "{records}"
            );
        }
    }

    #[test]
    fn a_target_resource_is_empty_or_has_an_id() {
        let target = |target: Value| {
            read(Kind::A, json!({ "targetResource": target })).map(|input| input.target)
        };
        assert_eq!(target(Value::Null), Ok(None));
        for empty in [json!({}), json!({"id": null})] {
            assert_eq!(target(empty), Ok(Some(String::new())));
        }
        assert_eq!(target(json!({"id": "/x"})), Ok(Some("/x".to_owned())));
        for malformed in [json!({"id": ""}), json!({"id": 1}), json!("/x"), json!([])] {
            assert!(
                matches!(target(malformed.clone()), Err(Refused::Malformed(_))),
                "{malformed}"
            );
        }
        assert!(matches!(
            target(json!({"id": "/x", "name": "y"})),
            Err(Refused::Unsupported(_))
        ));
    }

    /// The NS and SOA record sets of a new zone with two name servers.
    fn zone_sets() -> [RecordSet; 2] {
        apex(&servers(), ["ns".to_owned(), "soa".to_owned()])
    }

    fn servers() -> [String; 2] {
        ["ns1.example.".to_owned(), "ns2.example.".to_owned()]
    }

    #[test]
    fn an_soa_record_is_complete_and_keeps_its_host_and_name() {
        let [_, soa] = zone_sets();
        for name in ["host", "email", "serialNumber", "minimumTTL"] {
            let mut records = soa.records.clone();
            records[name] = Value::Null;
            assert!(
                matches!(
                    read(Kind::Soa, json!({ "SOARecord": records })),
                    Err(Refused::Unsupported(_))
                ),
                "{name}"
            );
        }
        let mut changed = soa.clone();
        changed.records["serialNumber"] = json!(2);
        assert_eq!(refuse(&changed, Some(&soa), &servers()), None);
        changed.records["host"] = json!("ns2.example.");
        assert!(refuse(&changed, Some(&soa), &servers()).is_some());
        let named = RecordSet {
            name: "www".to_owned(),
            ..soa
        };
        assert!(refuse(&named, None, &servers()).is_some());
    }

    #[test]
    fn a_zones_ns_record_set_keeps_its_assigned_name_servers() {
        let [ns, _] = zone_sets();
        let with = |name: &str, servers: &[&str]| RecordSet {
            name: name.to_owned(),
            records: servers
                .iter()
                .map(|server| json!({ "nsdname": server }))
                .collect(),
            ..ns.clone()
        };
        let refused = |set: &RecordSet| refuse(set, Some(&ns), &servers()).is_some();
        assert!(!refused(&with(
            "@",
            &["ns.other.example.", "ns2.example.", "ns1.example."]
        )));
        assert!(refused(&with("@", &["ns1.example."])));
        assert!(refused(&with("@", &[])));
        assert!(!refused(&with("child", &["ns.other.example."])));
        assert!(refused(&with("*", &["ns.other.example."])));
        assert!(refused(&with("*.child", &["ns.other.example."])));
    }

    #[test]
    fn a_record_set_holds_as_many_records_as_azure_takes() {
        let addresses =
            |count| json!({"ARecords": vec![json!({"ipv4Address": "192.0.2.1"}); count]});
        read(Kind::A, addresses(20)).expect("accepted");
        assert!(matches!(
            read(Kind::A, addresses(21)),
            Err(Refused::Unsupported(_))
        ));
        let texts = |count| json!({"TXTRecords": vec![json!({"value": ["a"]}); count]});
        read(Kind::Txt, texts(400)).expect("accepted");
        assert!(matches!(
            read(Kind::Txt, texts(401)),
            Err(Refused::Unsupported(_))
        ));
    }

    #[test]
    fn txt_strings_hold_255_characters_and_4096_together() {
        let texts = |lengths: &[usize]| {
            let values: Vec<String> = lengths.iter().map(|length| "a".repeat(*length)).collect();
            read(Kind::Txt, json!({"TXTRecords": [{ "value": values }]}))
        };
        texts(&[255]).expect("accepted");
        assert!(matches!(texts(&[256]), Err(Refused::Unsupported(_))));
        let mut full = vec![255; 16];
        full.push(16);
        texts(&full).expect("accepted");
        full.push(1);
        assert!(matches!(texts(&full), Err(Refused::Unsupported(_))));
    }

    #[test]
    fn a_record_set_name_is_the_apex_or_labels_with_a_leading_wildcard() {
        for taken in ["@", "www", "*", "*.foo", "_sip._tcp", "a.b"] {
            assert!(valid_name(taken, "contoso.example"), "{taken}");
        }
        let long = ["a"; 125].join(".");
        for refused in ["", "foo.*", "a*", "a..b", "www.", "a/b", "@.a", &long] {
            assert!(!valid_name(refused, "contoso.example"), "{refused}");
        }
    }
}
