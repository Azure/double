//! The record sets of a zone: their types, how a request body describes one, and the document
//! `RecordSets_Get` returns, as the `RecordSet` and `RecordSetProperties` definitions of the
//! 2018-05-01 specification give them.

use std::net::{Ipv4Addr, Ipv6Addr};

use serde_json::{Map, Value, json};

/// A record type in the specification's `RecordType` enum that the provider reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    A,
    Aaaa,
    Cname,
    Mx,
    Ns,
    Soa,
    Txt,
}

/// What a `{recordType}` path segment names.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Segment {
    /// A type the provider serves.
    Served(Kind),
    /// A type the specification's `RecordType` enum lists that the provider doesn't serve.
    Unserved(&'static str),
    /// Anything else.
    Unknown,
}

impl Kind {
    /// The types in the specification's `RecordType` enum that the provider doesn't serve.
    const UNSERVED: [&'static str; 3] = ["CAA", "PTR", "SRV"];

    /// Reads a `{recordType}` segment in any letter case.
    pub(crate) fn of(segment: &str) -> Segment {
        let kind = match segment.to_ascii_uppercase().as_str() {
            "A" => Self::A,
            "AAAA" => Self::Aaaa,
            "CNAME" => Self::Cname,
            "MX" => Self::Mx,
            "NS" => Self::Ns,
            "SOA" => Self::Soa,
            "TXT" => Self::Txt,
            other => {
                return Self::UNSERVED
                    .into_iter()
                    .find(|unserved| *unserved == other)
                    .map_or(Segment::Unknown, Segment::Unserved);
            }
        };
        Segment::Served(kind)
    }

    /// The type as the specification's `RecordType` enum spells it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::Aaaa => "AAAA",
            Self::Cname => "CNAME",
            Self::Mx => "MX",
            Self::Ns => "NS",
            Self::Soa => "SOA",
            Self::Txt => "TXT",
        }
    }

    /// The `RecordSetProperties` property that holds this type's records.
    fn property(self) -> &'static str {
        match self {
            Self::A => "ARecords",
            Self::Aaaa => "AAAARecords",
            Self::Cname => "CNAMERecord",
            Self::Mx => "MXRecords",
            Self::Ns => "NSRecords",
            Self::Soa => "SOARecord",
            Self::Txt => "TXTRecords",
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
            Self::Soa => Actions {
                read: "Microsoft.Network/dnszones/SOA/read",
                write: "Microsoft.Network/dnszones/SOA/write",
                delete: "Microsoft.Network/dnszones/SOA/delete",
            },
            Self::Txt => Actions {
                read: "Microsoft.Network/dnszones/TXT/read",
                write: "Microsoft.Network/dnszones/TXT/write",
                delete: "Microsoft.Network/dnszones/TXT/delete",
            },
        }
    }

    /// Whether a request may create, replace or update a record set of this type. The apex NS and
    /// SOA record sets come with the zone, and the use case writes no other NS or SOA record set.
    pub(crate) fn writable(self) -> bool {
        !matches!(self, Self::Ns | Self::Soa)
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

/// The record properties of every type in `RecordSetProperties`, which a body for another type
/// must leave out or send empty.
const RECORD_PROPERTIES: [&str; 11] = [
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
    "targetResource",
];

/// The writable properties of `RecordSetProperties` a body may send, beside the records of its
/// type. `fqdn` and `provisioningState` are read-only, and a body that sends them is ignored there.
const OTHER_PROPERTIES: [&str; 4] = ["metadata", "TTL", "fqdn", "provisioningState"];

/// One record set: its type, its name as the request that created it sent it, its `ETag`, and its
/// TTL, metadata and records.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecordSet {
    pub(crate) kind: Kind,
    pub(crate) name: String,
    pub(crate) etag: String,
    pub(crate) ttl: u64,
    pub(crate) metadata: Option<Value>,
    pub(crate) records: Value,
}

/// The parts of a record set a request body sends: each is `None` when the body leaves it out.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Input {
    pub(crate) ttl: Option<u64>,
    pub(crate) metadata: Option<Value>,
    pub(crate) records: Option<Value>,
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
    Ok(input)
}

/// Refuses a field of `object` that isn't one of `names`, unless it's null. `place` says where the
/// field is, before its name.
fn known(object: &Map<String, Value>, names: &[&str], place: &str) -> Result<(), Refused> {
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

/// Checks the records of a `kind` record set against the specification's `ARecord`, `AaaaRecord`,
/// `CnameRecord`, `MxRecord` and `TxtRecord` definitions, and returns them as stored.
fn records(kind: Kind, value: &Value) -> Result<Value, Refused> {
    let malformed =
        |what: &str| Refused::Malformed(format!("properties.{}: {what}", kind.property()));
    let place = format!("{} with the field", kind.property());
    let only = |record: &Value, names: &[&str]| {
        record
            .as_object()
            .ok_or_else(|| malformed("each record must be an object."))
            .and_then(|record| known(record, names, &place))
    };
    if kind == Kind::Cname {
        only(value, &["cname"])?;
        let cname = value["cname"]
            .as_str()
            .filter(|cname| !cname.is_empty())
            .ok_or_else(|| malformed("a CNAME record needs a cname."))?;
        return Ok(json!({ "cname": cname }));
    }
    let items = value
        .as_array()
        .ok_or_else(|| malformed("the records must be an array."))?;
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
    let mut text = 0;
    let mut stored = Vec::with_capacity(items.len());
    for item in items {
        stored.push(match kind {
            Kind::A => {
                only(item, &["ipv4Address"])?;
                let address = item["ipv4Address"]
                    .as_str()
                    .and_then(|address| address.parse::<Ipv4Addr>().ok())
                    .ok_or_else(|| malformed("each A record needs an IPv4 ipv4Address."))?;
                json!({ "ipv4Address": address.to_string() })
            }
            Kind::Aaaa => {
                only(item, &["ipv6Address"])?;
                let address = item["ipv6Address"]
                    .as_str()
                    .and_then(|address| address.parse::<Ipv6Addr>().ok())
                    .ok_or_else(|| malformed("each AAAA record needs an IPv6 ipv6Address."))?;
                json!({ "ipv6Address": address.to_string() })
            }
            Kind::Mx => {
                only(item, &["preference", "exchange"])?;
                let sent = &item["preference"];
                if !whole(sent) {
                    return Err(malformed("each MX record needs a whole number preference."));
                }
                let preference = sent
                    .as_u64()
                    .and_then(|preference| u16::try_from(preference).ok())
                    .ok_or_else(|| {
                        Refused::Unsupported(format!(
                            "the MX preference {sent}, outside 0 to 65535"
                        ))
                    })?;
                let exchange = item["exchange"]
                    .as_str()
                    .filter(|exchange| !exchange.is_empty())
                    .ok_or_else(|| malformed("each MX record needs an exchange."))?;
                json!({ "preference": preference, "exchange": exchange })
            }
            Kind::Txt => {
                only(item, &["value"])?;
                let values = item["value"]
                    .as_array()
                    .filter(|values| values.iter().all(Value::is_string))
                    .ok_or_else(|| malformed("each TXT record needs a value array of strings."))?;
                for length in values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|value| value.chars().count())
                {
                    text += length;
                    if length > MAX_TXT_STRING || text > MAX_TXT_TOTAL {
                        return Err(Refused::Unsupported(format!(
                            "TXT text longer than the {MAX_TXT_STRING} characters a string or the {MAX_TXT_TOTAL} characters a record set takes in Azure DNS"
                        )));
                    }
                }
                json!({ "value": values })
            }
            Kind::Cname | Kind::Ns | Kind::Soa => {
                return Err(Refused::Unsupported(format!(
                    "writing a {} record set",
                    kind.name()
                )));
            }
        });
    }
    Ok(Value::Array(stored))
}

impl RecordSet {
    /// The record set's `RecordSet` document in the zone whose resource ID is `zone_id` and whose
    /// name is `zone`.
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
        properties.insert(self.kind.property().to_owned(), self.records.clone());
        json!({
            "id": format!("{zone_id}/{}/{}", self.kind.name(), self.name),
            "name": self.name,
            "type": format!("Microsoft.Network/dnszones/{}", self.kind.name()),
            "etag": self.etag,
            "properties": properties,
        })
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
        matches!(Kind::of(kind), Segment::Served(served) if key(served, name) == text)
            && valid_name(name, zone)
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
        },
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Input, Kind, Refused, Segment, input, valid_name};

    #[test]
    fn record_types_read_in_any_case_and_name_the_unserved_ones() {
        assert_eq!(Kind::of("a"), Segment::Served(Kind::A));
        assert_eq!(Kind::of("Aaaa"), Segment::Served(Kind::Aaaa));
        assert_eq!(Kind::of("TXT"), Segment::Served(Kind::Txt));
        assert_eq!(Kind::of("srv"), Segment::Unserved("SRV"));
        assert_eq!(Kind::of("all"), Segment::Unknown);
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
        let alias = json!({"properties": {"TTL": 60, "targetResource": {"id": "/x"}}});
        assert!(matches!(
            input(Kind::A, alias.to_string().as_bytes()),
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
