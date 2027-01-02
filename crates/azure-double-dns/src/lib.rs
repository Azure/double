//! The `dns` provider for Azure Double: Azure DNS public zones and their record sets, served on the
//! Resource Manager listener as `Microsoft.Network/dnsZones` at api-version 2018-05-01, in
//! [azure-rest-api-specs@48a49f06](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json).
//!
//! Every route declares [`Access`], so Resource Manager's checks run before this provider sees a
//! request: the api-version, the caller's token, the authorization point, the subscription and,
//! under a resource group, the group. A zone and its record sets live in one entry of a versioned
//! store, so a record set write is one conditional write of its zone, and a zone's delete takes
//! its record sets with it. The zones register with the instance's resource index, so Resource
//! Manager sees a zone in a group it's asked to delete.
//!
//! A failed precondition, a delete of the apex SOA record set and a zone delete's `Location` link
//! get the answers that Azure PowerShell's
//! [zone](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.ZoneTests) and
//! [record set](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests)
//! recordings show at the same api-version.
//!
//! Where no source shows Azure DNS's answer, such as a malformed body, an `If-Match` for a resource
//! that doesn't exist, a `PATCH` with a stale `If-Match`, a CNAME record set beside another record
//! set of its name, a name, number or count outside the published limits, a `$top` of 0, a delete of
//! the apex NS record set, an alias of anything but a record set of its type in its own zone, or a
//! change to the apex SOA record's host or to the name servers assigned to the zone, the provider
//! answers Azure Double's own `501` and changes nothing.

mod alias;
mod list;
mod records;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use azure_double_ambient::Randomness;
use azure_double_provider::cloud::DEFAULT_SUFFIX;
use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::registry::{Built, Declaration};
use azure_double_provider::resources::{self, Admission, Holdings, RESOURCES, Resources, decode};
use azure_double_provider::{
    ADMISSION, Access, Bytes, Call, Host, Origins, Provider, Request, Response, Route, response,
    routes,
};
use azure_double_state::{Precondition, PutRefused, Snapshot, Store, Version, Versioned};
use serde_json::{Map, Value, json};

use list::{Page, refuse_query};
use records::{Actions, Input, Kind, RecordSet, Refused};

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = "dns";

/// The service's one-line summary.
const SUMMARY: &str = "Azure DNS public zones and record sets.";

/// The one `Microsoft.Network/dnsZones` api-version the routes serve, the version the released
/// `Azure.ResourceManager.Dns` 1.1.1 client sends.
const API_VERSION: &str = "2018-05-01";

/// The resource type of a zone, as Azure DNS spells it in a zone's `id` and `type`.
const ZONE_TYPE: &str = "Microsoft.Network/dnszones";

/// The record sets a zone holds, its apex NS and SOA record sets included, which is also the
/// `maxNumberOfRecordSets` a zone reports, as the recorded `DnsZoneTest` sessions show.
const MAX_RECORD_SETS: usize = 10_000;

/// The public zones a subscription holds, by the default quota in
/// [Azure DNS limits](https://learn.microsoft.com/azure/azure-resource-manager/management/azure-subscription-service-limits#azure-dns-limits).
const MAX_ZONES: usize = 250;

/// The seconds a zone delete's `Retry-After` asks a client to wait before it polls.
const RETRY_AFTER: &str = "1";

// The operations of the 2018-05-01 specification that `docs/services/services.yaml` pins. A path
// that two templates match goes to the first, so the two lists of a zone's record sets come before
// the list by type.
routes! {
    #[derive(Clone, Copy, Debug)]
    enum Operation<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}", operation = "Zones_CreateOrUpdate")]
        PutZone { subscriptionId, resourceGroupName, zoneName } = "dns-zone-create-or-update",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}", operation = "Zones_Get")]
        GetZone { subscriptionId, resourceGroupName, zoneName } = "dns-zone-get",
        #[route(PATCH, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}", operation = "Zones_Update")]
        PatchZone { subscriptionId, resourceGroupName, zoneName } = "dns-zone-update",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}", operation = "Zones_Delete")]
        DeleteZone { subscriptionId, resourceGroupName, zoneName } = "dns-zone-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones", operation = "Zones_ListByResourceGroup")]
        ListGroupZones { subscriptionId, resourceGroupName } = "dns-zones-list-by-resource-group",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.Network/dnszones", operation = "Zones_List")]
        ListZones { subscriptionId } = "dns-zones-list",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}/recordsets", operation = "RecordSets_ListByDnsZone")]
        ListRecords { subscriptionId, resourceGroupName, zoneName } = "dns-record-sets-list-by-zone",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}/all", operation = "RecordSets_ListAllByDnsZone")]
        ListAllRecords { subscriptionId, resourceGroupName, zoneName } = "dns-record-sets-list-all-by-zone",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}/{recordType}", operation = "RecordSets_ListByType")]
        ListRecordsByType { subscriptionId, resourceGroupName, zoneName, recordType } = "dns-record-sets-list-by-type",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}", operation = "RecordSets_CreateOrUpdate")]
        PutRecord { subscriptionId, resourceGroupName, zoneName, recordType, relativeRecordSetName } = "dns-record-set-create-or-update",
        #[route(PATCH, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}", operation = "RecordSets_Update")]
        PatchRecord { subscriptionId, resourceGroupName, zoneName, recordType, relativeRecordSetName } = "dns-record-set-update",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}", operation = "RecordSets_Get")]
        GetRecord { subscriptionId, resourceGroupName, zoneName, recordType, relativeRecordSetName } = "dns-record-set-get",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}", operation = "RecordSets_Delete")]
        DeleteRecord { subscriptionId, resourceGroupName, zoneName, recordType, relativeRecordSetName } = "dns-record-set-delete",
        #[route(POST, "/subscriptions/{subscriptionId}/providers/Microsoft.Network/getDnsResourceReference", operation = "DnsResourceReference_GetByTargetResources")]
        ListReferences { subscriptionId } = "dns-resource-reference-get-by-target-resources",
        // The `Azure-AsyncOperation` link of a zone delete, which the recorded `DnsZoneTest/Delete`
        // session shows and the client polls. No published operation defines it.
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsoperationstatuses/{operationId}")]
        GetStatus { subscriptionId, resourceGroupName, operationId } = "dns-operation-status",
        // The `Location` link of a zone delete. No published operation defines it either.
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/dnsoperationresults/{operationId}")]
        GetResult { subscriptionId, resourceGroupName, operationId } = "dns-operation-result",
    }
}

/// The service `dns`, which serves zones and record sets on the Resource Manager listener and
/// registers its zones with the platform's [`RESOURCES`] index.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, SUMMARY, |handles| {
        let resources = handles.require(&RESOURCES)?;
        Ok(Built::new().provider(Box::new(Dns::new(resources))))
    })
    .needs(&RESOURCES)
    .needs(&ADMISSION)
    .hosts(&[Host::ResourceManager])
}

/// The zones of every subscription, and the delete operations a client polls.
struct Dns {
    /// Each zone with its record sets, keyed by [`Target::key`].
    zones: Arc<Store<Zone>>,
    /// Each zone delete, keyed by the ID of its operation.
    deletes: Store<ZoneDelete>,
    resources: Resources,
    /// The seed of the `ETags` and operation IDs, drawn once when the provider starts.
    seed: u64,
    /// How many `ETags` and operation IDs the provider has generated.
    identifiers: AtomicU64,
}

/// One public zone.
#[derive(Clone, Debug)]
struct Zone {
    /// The zone's resource ID.
    id: String,
    /// The zone's name, as the request that created it sent it.
    name: String,
    etag: String,
    tags: Value,
    name_servers: Vec<String>,
    /// The zone's record sets, keyed by [`records::key`].
    records: BTreeMap<String, RecordSet>,
    /// The incarnation of the group that admitted the write that published the zone, which write
    /// it was, and whether the write confirmed it.
    admission: Admission,
}

/// The subscription, resource group and [key](Target::key), in lowercase, of a deleted zone.
#[derive(Clone, Debug)]
struct ZoneDelete {
    subscription: String,
    group: String,
    zone: String,
}

/// The zones one provider holds, as the Resource Manager's resource index reads them.
struct Held(Weak<Store<Zone>>);

impl Holdings for Held {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0.upgrade().map_or_else(Vec::new, |zones| {
            zones
                .snapshot()
                .iter()
                .filter(|(_, entry)| resources::is_under(&entry.value.id, scope))
                .map(|(_, entry)| entry.value.admission)
                .collect()
        })
    }
}

impl Dns {
    /// No zones, registered with the instance's resource index `resources`.
    fn new(resources: Resources) -> Self {
        let zones = Arc::new(Store::new());
        resources.register(NAME, Arc::new(Held(Arc::downgrade(&zones))));
        Self {
            zones,
            deletes: Store::new(),
            resources,
            seed: Randomness::new().seed(),
            identifiers: AtomicU64::new(0),
        }
    }

    /// A new `ETag` or operation ID: a GUID from the shared randomness source.
    fn identifier(&self) -> String {
        let position = self.identifiers.fetch_add(1, Ordering::Relaxed);
        Randomness::guid_at(self.seed, position).to_string()
    }

    /// The zone at `key`, unless its write hasn't confirmed it or the group incarnation that
    /// admitted it is gone.
    fn find(&self, key: &str) -> Option<Versioned<Zone>> {
        self.zones
            .get(key)
            .filter(|entry| self.visible(&entry.value))
    }

    /// Whether a client can read `zone`, which the caller read from the store.
    fn visible(&self, zone: &Zone) -> bool {
        self.resources.reachable(&zone.id, &zone.admission)
    }

    /// Whether `zone` is visible, or will be once the request creating it confirms it. A zone that
    /// a deleted group left in the store isn't held.
    fn held(&self, zone: &Zone) -> bool {
        self.resources.admits(&zone.id, &zone.admission)
    }
}

impl Provider for Dns {
    fn routes(&self) -> Vec<Route> {
        Operation::routes()
    }

    /// The checks Resource Manager runs before [`Dns::handle`], with the action the authorization
    /// point decides, as
    /// [Azure permissions for networking](https://learn.microsoft.com/azure/role-based-access-control/permissions/networking#microsoftnetwork)
    /// names it. A record set's action names its type.
    fn access(&self, call: &Call<'_>) -> Option<Access> {
        let action = match Operation::of(call)? {
            Operation::PutZone { .. } | Operation::PatchZone { .. } => {
                "Microsoft.Network/dnszones/write"
            }
            Operation::DeleteZone { .. } => "Microsoft.Network/dnszones/delete",
            Operation::GetZone { .. }
            | Operation::ListGroupZones { .. }
            | Operation::ListZones { .. } => "Microsoft.Network/dnszones/read",
            Operation::ListRecords { .. } => "Microsoft.Network/dnszones/recordsets/read",
            Operation::ListAllRecords { .. } => "Microsoft.Network/dnszones/all/read",
            Operation::ListRecordsByType { recordType, .. }
            | Operation::GetRecord { recordType, .. } => actions(recordType).read,
            Operation::PutRecord { recordType, .. } | Operation::PatchRecord { recordType, .. } => {
                actions(recordType).write
            }
            Operation::DeleteRecord { recordType, .. } => actions(recordType).delete,
            Operation::ListReferences { .. } => "Microsoft.Network/getDnsResourceReference/action",
            Operation::GetStatus { .. } => "Microsoft.Network/dnsoperationstatuses/read",
            Operation::GetResult { .. } => "Microsoft.Network/dnsoperationresults/read",
        };
        Some(Access {
            action,
            api_versions: &[API_VERSION],
            unsupported_version,
        })
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(operation) = Operation::of(call) else {
            return Answer::unsupported("Azure Double doesn't implement this Azure DNS request.")
                .response();
        };
        self.answer(call, operation)
            .unwrap_or_else(|refused| refused)
            .response()
    }
}

/// The actions of the record type a `{recordType}` segment names.
fn actions(segment: &str) -> Actions {
    Kind::of(&decode(segment)).map_or(Actions::ANY, Kind::actions)
}

/// The record type a `{recordType}` segment names, or the refusal of one the provider doesn't
/// serve.
fn served(segment: &str) -> Result<Kind, Answer> {
    let segment = decode(segment);
    Kind::of(&segment).ok_or_else(|| {
        Answer::unsupported(&format!(
            "Azure Double doesn't implement the record type or list '{segment}'."
        ))
    })
}

/// The answer to a request without the one api-version the routes serve: Resource Manager's
/// published `400 MissingApiVersionParameter` when it sent none, and Azure Double's own `501`
/// otherwise.
fn unsupported_version(sent: &[&str]) -> Response {
    if sent.is_empty() {
        Answer::error(
            StatusCode::BAD_REQUEST,
            "MissingApiVersionParameter",
            "The api-version query parameter (?api-version=) is required for all requests.",
        )
    } else {
        Answer::unsupported(&format!(
            "Azure Double serves Microsoft.Network/dnsZones only at api-version={API_VERSION}, sent exactly once, not {}.",
            sent.join(",")
        ))
    }
    .response()
}

/// The subscription, resource group and zone a request names: as sent, percent-decoded, for IDs
/// and messages.
struct Target {
    subscription: String,
    group: String,
    zone: String,
}

impl Target {
    /// The zone that three path segments name.
    fn new(subscription: &str, group: &str, zone: &str) -> Self {
        Self {
            subscription: decode(subscription),
            group: decode(group),
            zone: decode(zone),
        }
    }

    /// The zone's key in the store: subscription, group and zone, each in lowercase, since
    /// Resource Manager compares the first two and DNS the third without regard to ASCII case.
    fn key(&self) -> String {
        format!(
            "{}/{}/{}",
            self.subscription.to_ascii_lowercase(),
            self.group.to_ascii_lowercase(),
            self.zone.to_ascii_lowercase()
        )
    }

    fn zone_id(&self) -> String {
        format!(
            "/subscriptions/{}/resourceGroups/{}/providers/{ZONE_TYPE}/{}",
            self.subscription, self.group, self.zone
        )
    }

    fn record_missing(&self, name: &str) -> Answer {
        Answer::not_found(&format!(
            "The resource record '{name}' does not exist in resource group '{}' of subscription '{}'.",
            self.group, self.subscription
        ))
    }
}

/// The name servers a zone reports: four host names under the service's name in the cloud's DNS
/// suffix, each ending in a dot, as the recorded `nameServers` do. They're names in the response,
/// not servers that answer queries.
fn name_servers(origins: &Origins) -> Vec<String> {
    let suffix = origins.cloud().suffix.as_deref().unwrap_or(DEFAULT_SUFFIX);
    (1..=4)
        .map(|server| format!("ns{server}-01.{NAME}.{suffix}."))
        .collect()
}

impl Zone {
    /// The zone's `Zone` document.
    fn document(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "type": ZONE_TYPE,
            "etag": self.etag,
            "location": "global",
            "tags": self.tags,
            "properties": {
                "maxNumberOfRecordSets": MAX_RECORD_SETS,
                "nameServers": self.name_servers,
                "numberOfRecordSets": self.records.len(),
                "zoneType": "Public",
            },
        })
    }
}

/// The tags of a `Zone` body, once each of its properties passes.
#[derive(Debug)]
struct ZoneInput {
    tags: Value,
}

/// Reads a `Zone` body. A body without a location or with a property of the wrong type, a location
/// other than `global`, a private zone, a virtual network, and a property the specification doesn't
/// define each get Azure Double's `501`. A null property counts as left out.
fn zone_input(body: &[u8]) -> Result<ZoneInput, Answer> {
    let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(body) else {
        return Err(Answer::malformed("The request body must be a JSON zone."));
    };
    if let Some((name, _)) = body.iter().find(|(name, value)| {
        !value.is_null()
            && ![
                "location",
                "tags",
                "properties",
                "etag",
                "id",
                "name",
                "type",
            ]
            .contains(&name.as_str())
    }) {
        return Err(Answer::unsupported(&format!(
            "Azure Double doesn't implement Zones_CreateOrUpdate with the property {name}."
        )));
    }
    let Some(location) = body.get("location").and_then(Value::as_str) else {
        return Err(Answer::malformed("A zone needs a location, as a string."));
    };
    if !location.eq_ignore_ascii_case("global") {
        return Err(Answer::unsupported(
            "Azure Double creates a zone only with the location global.",
        ));
    }
    let tags = tags(&body)?.unwrap_or_else(|| json!({}));
    match body.get("properties") {
        None | Some(Value::Null) => {}
        Some(Value::Object(properties)) => {
            for (name, value) in properties.iter().filter(|(_, value)| !value.is_null()) {
                let typed = match name.as_str() {
                    "zoneType" => value.is_string(),
                    "registrationVirtualNetworks" | "resolutionVirtualNetworks" => value.is_array(),
                    _ => true,
                };
                if !typed {
                    return Err(Answer::malformed(&format!(
                        "The zone's properties.{name} has the wrong type."
                    )));
                }
                let honored = match name.as_str() {
                    // Read-only: the specification ignores any value a request sends.
                    "maxNumberOfRecordSets"
                    | "maxNumberOfRecordsPerRecordSet"
                    | "numberOfRecordSets"
                    | "nameServers" => true,
                    "zoneType" => value.as_str() == Some("Public"),
                    "registrationVirtualNetworks" | "resolutionVirtualNetworks" => {
                        value.as_array().is_some_and(Vec::is_empty)
                    }
                    _ => false,
                };
                if !honored {
                    return Err(Answer::unsupported(&format!(
                        "Azure Double serves public zones only, and doesn't implement Zones_CreateOrUpdate with properties.{name} {value}."
                    )));
                }
            }
        }
        Some(_) => {
            return Err(Answer::malformed(
                "The zone's properties must be an object.",
            ));
        }
    }
    Ok(ZoneInput { tags })
}

/// The tags of a request body, or `None` when it leaves them out or sends null.
fn tags(body: &Map<String, Value>) -> Result<Option<Value>, Answer> {
    match body.get("tags") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(tags)) if tags.values().all(Value::is_string) => {
            Ok(Some(Value::Object(tags.clone())))
        }
        Some(_) => Err(Answer::malformed("The tags must be an object of strings.")),
    }
}

/// Reads the tags of a `ZoneUpdate` body, the one property the specification defines there. No
/// source shows Azure DNS's answer to a body without them, or with another property.
fn zone_update(body: &[u8]) -> Result<Value, Answer> {
    let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(body) else {
        return Err(Answer::malformed("The request body must be a JSON object."));
    };
    if let Some((name, _)) = body
        .iter()
        .find(|(name, value)| !value.is_null() && name.as_str() != "tags")
    {
        return Err(Answer::unsupported(&format!(
            "Azure Double doesn't implement Zones_Update with the property {name}."
        )));
    }
    tags(&body)?.ok_or_else(|| Answer::malformed("An update of a zone needs tags."))
}

/// A request's `If-Match` and `If-None-Match` conditions.
struct Conditions {
    /// The `ETag` `If-Match` names, without quotes or a weak prefix, or `*`.
    if_match: Option<String>,
    /// Whether the request sent `If-None-Match: *`. The specification ignores any other value.
    if_none_match: bool,
    /// Whether the request is a `PATCH`.
    patch: bool,
}

impl Conditions {
    fn of(request: &Request) -> Self {
        let header = |name| {
            request
                .headers()
                .get(name)
                .map(|value| value.to_str().unwrap_or_default().trim().to_owned())
        };
        Self {
            if_match: header("if-match")
                .map(|tag| tag.trim_start_matches("W/").trim_matches('"').to_owned()),
            if_none_match: header("if-none-match").as_deref() == Some("*"),
            patch: request.method() == Method::PATCH,
        }
    }

    /// Checks the conditions against the `ETag` of the resource the request changes, or `None` when
    /// it doesn't exist. `resource` names it in the answer, such as `Zone contoso.example`.
    ///
    /// A condition that an existing resource fails gets the `412` of the
    /// [`TestZoneSetEtagMismatch`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.ZoneTests/TestZoneSetEtagMismatch.json),
    /// [`TestZoneNewAlreadyExists`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.ZoneTests/TestZoneNewAlreadyExists.json),
    /// [`TestRecordSetEtagMismatch`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetEtagMismatch.json) and
    /// [`TestRecordSetnewAlreadyExists`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetnewAlreadyExists.json)
    /// recordings, which show a `PUT` and a delete. No source gives the answer to a `PATCH` with a
    /// stale `If-Match`, or to an `If-Match` for a resource that doesn't exist, so each gets Azure
    /// Double's `501`.
    fn check(&self, resource: &str, current: Option<&str>) -> Result<(), Answer> {
        let failed = match (&self.if_match, current) {
            (Some(_), None) => {
                return Err(Answer::unsupported(&format!(
                    "The {resource} that the request's If-Match condition names doesn't exist. Microsoft Learn says Azure DNS refuses such a change, but no published source gives its status and error code, so Azure Double answers 501 and changes nothing."
                )));
            }
            (Some(tag), Some(current)) if tag != "*" && tag != current => {
                if self.patch {
                    return Err(Answer::unsupported(&format!(
                        "The current ETag of {resource} doesn't match the request's If-Match. No published source gives Azure DNS's answer to a PATCH with a stale If-Match, so Azure Double answers 501 and changes nothing."
                    )));
                }
                "has been modified (etag mismatch)"
            }
            (_, Some(_)) if self.if_none_match => {
                "exists already and hence cannot be created again"
            }
            _ => return Ok(()),
        };
        Err(Answer::refused(
            StatusCode::PRECONDITION_FAILED,
            "PreconditionFailed",
            &format!("The {resource} {failed}."),
        ))
    }
}

impl Dns {
    /// Answers `operation`, or gives the refusal of a request the provider doesn't serve as the
    /// error.
    fn answer(&self, call: &Call<'_>, operation: Operation<'_>) -> Result<Answer, Answer> {
        refuse_query(call.request, operation.parameters())?;
        refuse_create_condition(call.request)?;
        Ok(match operation {
            Operation::PutZone {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
            } => self.put_zone(call, &Target::new(sub, group, zone)),
            Operation::GetZone {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
            } => self.get_zone(&Target::new(sub, group, zone)),
            Operation::PatchZone {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
            } => self.update_zone(call, &Target::new(sub, group, zone)),
            Operation::DeleteZone {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
            } => self.delete_zone(call, &Target::new(sub, group, zone)),
            Operation::ListGroupZones {
                subscriptionId: sub,
                resourceGroupName: group,
            } => self.list_zones(call, &decode(sub), Some(&decode(group)))?,
            Operation::ListZones {
                subscriptionId: sub,
            } => self.list_zones(call, &decode(sub), None)?,
            Operation::ListRecords {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
            }
            | Operation::ListAllRecords {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
            } => self.list_records(call, &Target::new(sub, group, zone), None)?,
            Operation::ListRecordsByType {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
                recordType,
            } => {
                let at = Target::new(sub, group, zone);
                self.list_records(call, &at, Some(served(recordType)?))?
            }
            Operation::PutRecord {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
                recordType,
                relativeRecordSetName: name,
            }
            | Operation::PatchRecord {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
                recordType,
                relativeRecordSetName: name,
            } => {
                let at = Target::new(sub, group, zone);
                self.write_record(call, &at, served(recordType)?, &decode(name))
            }
            Operation::GetRecord {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
                recordType,
                relativeRecordSetName: name,
            } => {
                let at = Target::new(sub, group, zone);
                self.get_record(&at, served(recordType)?, &decode(name))
            }
            Operation::DeleteRecord {
                subscriptionId: sub,
                resourceGroupName: group,
                zoneName: zone,
                recordType,
                relativeRecordSetName: name,
            } => {
                let at = Target::new(sub, group, zone);
                self.delete_record(call, &at, served(recordType)?, &decode(name))
            }
            Operation::ListReferences {
                subscriptionId: sub,
            } => self.list_references(call, sub)?,
            Operation::GetStatus {
                subscriptionId: sub,
                resourceGroupName: group,
                operationId,
            } => self.finished(sub, group, operationId, json!({"status": "Succeeded"})),
            Operation::GetResult {
                subscriptionId: sub,
                resourceGroupName: group,
                operationId,
            } => self.finished(sub, group, operationId, json!(true)),
        })
    }

    /// `Zones_CreateOrUpdate`: creates the zone, with its apex NS and SOA record sets, and answers
    /// 201, or replaces an existing zone's tags, keeps its record sets and answers 200. The write
    /// publishes through the instance's resource index, so the group that holds the zone agrees
    /// with it, as Key Vault and Storage do.
    ///
    /// Of several requests that create one zone at once, one answers 201. Until the group has
    /// confirmed that zone, the others get `409 Conflict` without waiting for it: the zone may
    /// still be taken back, so neither "created" nor "exists already" is known to be right.
    fn put_zone(&self, call: &Call<'_>, at: &Target) -> Answer {
        if !valid_zone_name(&at.zone) {
            return Answer::unsupported(&format!(
                "Microsoft Learn says a public zone's name has 1 to 63 characters in 2 to 34 labels of letters, digits, underscores and hyphens, which '{}' doesn't. No published source gives Azure DNS's answer, so Azure Double answers 501 and changes nothing.",
                at.zone
            ));
        }
        let input = match zone_input(call.request.body()) {
            Ok(input) => input,
            Err(refused) => return refused,
        };
        let conditions = Conditions::of(call.request);
        let key = at.key();
        let id = at.zone_id();
        let servers = name_servers(call.origins);
        let published = self.resources.commit(
            &id,
            |admission| loop {
                if let Some(written) =
                    self.write_zone(&key, &id, at, &input, &conditions, &servers, admission)
                {
                    return written;
                }
            },
            |(answer, version)| {
                (
                    answer.clone(),
                    version.and_then(|version| self.seal(&key, version)),
                )
            },
            |(_, version)| {
                if let Some(version) = version {
                    let _ = self.zones.delete(&key, Precondition::Matches(*version));
                }
            },
        );
        match published {
            Ok((answer, _)) => answer,
            Err(refused) => Answer::passed(refused),
        }
    }

    /// Writes the zone over the entry it reads at `key`, and returns what [`Resources::commit`]
    /// publishes, or `None` when another write changed the entry first and the caller retries.
    #[expect(
        clippy::too_many_arguments,
        reason = "one write's request, conditions and admission"
    )]
    fn write_zone(
        &self,
        key: &str,
        id: &str,
        at: &Target,
        input: &ZoneInput,
        conditions: &Conditions,
        servers: &[String],
        admission: Admission,
    ) -> Option<((Answer, Option<Version>), Admission)> {
        // The entry the write replaces, and the zone a client can read there: an entry that a
        // deleted group's incarnation admitted is replaced as if no zone were there.
        let current = self.zones.get(key);
        let visible = current.as_ref().filter(|entry| self.visible(&entry.value));
        let refused = |answer| Some(((answer, None), admission));
        if let Some(entry) = &current {
            if admission.predates(&entry.value.admission) {
                return refused(Answer::error(
                    StatusCode::NOT_FOUND,
                    "ResourceGroupNotFound",
                    &format!("Resource group '{}' could not be found.", at.group),
                ));
            }
            if visible.is_none() && self.held(&entry.value) {
                return refused(Answer::error(
                    StatusCode::CONFLICT,
                    "Conflict",
                    &format!(
                        "Another request is creating the zone '{}'. Try again.",
                        at.zone
                    ),
                ));
            }
        }
        if let Err(answer) = conditions.check(
            &format!("Zone {}", at.zone),
            visible.map(|entry| entry.value.etag.as_str()),
        ) {
            return refused(answer);
        }
        let stored = admission.replacing(current.as_ref().map(|entry| &entry.value.admission));
        let zone = if let Some(entry) = visible {
            Zone {
                etag: self.identifier(),
                tags: input.tags.clone(),
                admission: stored,
                ..(*entry.value).clone()
            }
        } else {
            let [ns, soa] = records::apex(servers, [self.identifier(), self.identifier()]);
            Zone {
                id: id.to_owned(),
                name: at.zone.clone(),
                etag: self.identifier(),
                tags: input.tags.clone(),
                name_servers: servers.to_vec(),
                records: BTreeMap::from([
                    (records::key(ns.kind, &ns.name), ns),
                    (records::key(soa.kind, &soa.name), soa),
                ]),
                admission: stored,
            }
        };
        let status = if visible.is_some() {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        };
        let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        let document = zone.document();
        let prefix = format!("{}/", at.subscription.to_ascii_lowercase());
        let within_quota = |zones: &Snapshot<Zone>| {
            // A zone that another request is still creating takes its place in the quota.
            let others = zones.iter().filter(|(other, entry)| {
                *other != key && other.starts_with(&prefix) && self.held(&entry.value)
            });
            if others.count() < MAX_ZONES {
                Ok(())
            } else {
                Err(())
            }
        };
        let version = match self
            .zones
            .put_checked(key, zone, precondition, within_quota)
        {
            Ok(version) => version,
            Err(PutRefused::Precondition(_)) => return None,
            Err(PutRefused::Check(())) => {
                return refused(Answer::unsupported(&format!(
                    "Azure's default quota is {MAX_ZONES} public zones per subscription. No published source gives Azure DNS's answer to another, so Azure Double answers 501 and changes nothing."
                )));
            }
        };
        Some(((Answer::resource(status, document), Some(version)), stored))
    }

    /// Marks the zone at `key` confirmed if it is still the one written at `version`, and returns
    /// the version of the mark.
    fn seal(&self, key: &str, version: Version) -> Option<Version> {
        let current = self
            .zones
            .get(key)
            .filter(|entry| entry.version == version)?;
        let mut sealed = Zone::clone(&current.value);
        sealed.admission.confirmed = true;
        self.zones
            .put(key, sealed, Precondition::Matches(version))
            .ok()
    }

    /// `Zones_Get`.
    fn get_zone(&self, at: &Target) -> Answer {
        match self.find(&at.key()) {
            Some(entry) => Answer::resource(StatusCode::OK, entry.value.document()),
            None => self.zone_missing(at),
        }
    }

    /// The 404 of a zone that doesn't exist. A zone that this provider deleted gets Azure DNS's own
    /// `NotFound`, as the [`TestZoneCrud`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.ZoneTests/TestZoneCrud.json)
    /// recording shows. Any other zone gets Resource Manager's `ResourceNotFound`, as the
    /// [`TestZoneSetNotFound`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.ZoneTests/TestZoneSetNotFound.json)
    /// recording shows.
    fn zone_missing(&self, at: &Target) -> Answer {
        let key = at.key();
        let deletes = self.deletes.snapshot();
        if deletes.iter().any(|(_, entry)| entry.value.zone == key) {
            return Answer::not_found(&format!(
                "The zone '{}' does not exist in resource group '{}' of subscription '{}'.",
                at.zone, at.group, at.subscription
            ));
        }
        Answer::error(
            StatusCode::NOT_FOUND,
            "ResourceNotFound",
            &format!(
                "The Resource 'Microsoft.Network/dnszones/{}' under resource group '{}' was not found.",
                at.zone, at.group
            ),
        )
    }

    /// `Zones_Update`: replaces the zone's tags with the ones the body sends, gives the zone a new
    /// `ETag`, and answers 200. Its record sets stay as they are. The tags replace the old ones
    /// instead of joining them, because `RemoveTag` in the released
    /// [`Azure.ResourceManager.Dns`](https://github.com/Azure/azure-sdk-for-net/blob/b3c4a18706e4821a11955a936182b7eb94cf0cb3/sdk/dns/Azure.ResourceManager.Dns/src/Generated/DnsZoneResource.cs#L677-L684)
    /// client removes a tag by sending the others.
    fn update_zone(&self, call: &Call<'_>, at: &Target) -> Answer {
        let tags = match zone_update(call.request.body()) {
            Ok(tags) => tags,
            Err(refused) => return refused,
        };
        let conditions = Conditions::of(call.request);
        let key = at.key();
        loop {
            let entry = self.find(&key);
            let current = entry.as_ref().map(|entry| entry.value.etag.as_str());
            if let Err(refused) = conditions.check(&format!("Zone {}", at.zone), current) {
                return refused;
            }
            let Some(entry) = entry else {
                return self.zone_missing(at);
            };
            let zone = Zone {
                etag: self.identifier(),
                tags: tags.clone(),
                ..(*entry.value).clone()
            };
            let document = zone.document();
            if self
                .zones
                .put(&key, zone, Precondition::Matches(entry.version))
                .is_ok()
            {
                return Answer::resource(StatusCode::OK, document);
            }
        }
    }

    /// `Zones_Delete`: deletes the zone and its record sets at once, and answers 202 with the
    /// `Azure-AsyncOperation`, `Location` and `Retry-After` headers the recorded
    /// `DnsZoneTest/Delete` session shows. The operation has already succeeded when the client polls it. A zone that
    /// doesn't exist answers 204, as the specification describes.
    fn delete_zone(&self, call: &Call<'_>, at: &Target) -> Answer {
        let conditions = Conditions::of(call.request);
        let key = at.key();
        loop {
            let entry = self.find(&key);
            let current = entry.as_ref().map(|entry| entry.value.etag.as_str());
            if let Err(refused) = conditions.check(&format!("Zone {}", at.zone), current) {
                return refused;
            }
            let Some(entry) = entry else {
                return Answer::empty(StatusCode::NO_CONTENT);
            };
            if matches!(
                self.zones
                    .delete(&key, Precondition::Matches(entry.version)),
                Ok(true)
            ) {
                break;
            }
        }
        let operation = self.identifier();
        let _ = self.deletes.put(
            &operation,
            ZoneDelete {
                subscription: at.subscription.to_ascii_lowercase(),
                group: at.group.to_ascii_lowercase(),
                zone: key,
            },
            Precondition::Absent,
        );
        let origin = call
            .origins
            .get(Host::ResourceManager)
            .unwrap_or_default()
            .trim_end_matches('/');
        let link = |kind: &str| {
            format!(
                "{origin}/subscriptions/{}/resourceGroups/{}/providers/Microsoft.Network/{kind}/{operation}?api-version={API_VERSION}",
                call.param("subscriptionId").unwrap_or_default(),
                call.param("resourceGroupName").unwrap_or_default(),
            )
        };
        Answer::empty(StatusCode::ACCEPTED)
            .header("azure-asyncoperation", &link("dnsoperationstatuses"))
            .header("location", &link("dnsoperationresults"))
            .header("retry-after", RETRY_AFTER)
    }

    /// The links of a zone delete: `200` with `body` for an operation that a delete in the same
    /// subscription and resource group started, and 404 otherwise. The `Azure-AsyncOperation`
    /// link's body is the status `Succeeded`, and the `Location` link's is `true`, as
    /// [`TestZoneCrud`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.ZoneTests/TestZoneCrud.json)
    /// records it.
    fn finished(&self, subscription: &str, group: &str, id: &str, body: Value) -> Answer {
        let (subscription, group, id) = (decode(subscription), decode(group), decode(id));
        match self.deletes.get(&id).filter(|entry| {
            entry.value.subscription == subscription.to_ascii_lowercase()
                && entry.value.group == group.to_ascii_lowercase()
        }) {
            Some(_) => Answer::json(StatusCode::OK, body),
            None => Answer::not_found(&format!("The operation '{id}' was not found.")),
        }
    }

    /// `Zones_ListByResourceGroup` and `Zones_List`: the zones of the resource group or the
    /// subscription, in pages ordered by resource group and name.
    fn list_zones(
        &self,
        call: &Call<'_>,
        subscription: &str,
        group: Option<&str>,
    ) -> Result<Answer, Answer> {
        let mut prefix = format!("{}/", subscription.to_ascii_lowercase());
        if let Some(group) = group {
            prefix.push_str(&group.to_ascii_lowercase());
            prefix.push('/');
        }
        let page = Page::of(call.request, &prefix, |key| {
            matches!(key.split('/').collect::<Vec<_>>()[..], [_, group, zone]
                if !group.is_empty() && valid_zone_name(zone))
        })?;
        // The snapshot iterates in key order, which is the resource group, then the zone's name.
        let snapshot = self.zones.snapshot();
        let zones = snapshot
            .iter()
            .filter(|(key, entry)| key.starts_with(&prefix) && self.visible(&entry.value))
            .map(|(key, entry)| (key, &*entry.value));
        Ok(page.answer(call, zones, Zone::document))
    }

    /// `RecordSets_ListByDnsZone` and `RecordSets_ListAllByDnsZone`, or `RecordSets_ListByType` for
    /// `kind`: the zone's record sets, in pages ordered by type and name.
    fn list_records(
        &self,
        call: &Call<'_>,
        at: &Target,
        kind: Option<Kind>,
    ) -> Result<Answer, Answer> {
        let prefix = kind.map_or_else(String::new, |kind| records::key(kind, ""));
        let page = Page::of(call.request, &prefix, |key| records::is_key(key, &at.zone))?;
        let Some(zone) = self.find(&at.key()) else {
            return Ok(self.zone_missing(at));
        };
        let zone = &zone.value;
        let sets = zone
            .records
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(key, set)| (key.as_str(), set));
        Ok(page.answer(call, sets, |set| set.document(&zone.id, &zone.name)))
    }

    /// `RecordSets_Get`.
    fn get_record(&self, at: &Target, kind: Kind, name: &str) -> Answer {
        let Some(zone) = self.find(&at.key()) else {
            return self.zone_missing(at);
        };
        let zone = &zone.value;
        match zone.records.get(&records::key(kind, name)) {
            Some(set) => Answer::resource(StatusCode::OK, set.document(&zone.id, &zone.name)),
            None => at.record_missing(name),
        }
    }

    /// `RecordSets_CreateOrUpdate` for a `replace`, which creates a record set and answers 201 or replaces one and
    /// answers 200, and `RecordSets_Update`, which changes the properties its body sends of an
    /// existing record set and answers 200. Each gives the record set a new `ETag` in one
    /// conditional write of its zone.
    fn write_record(&self, call: &Call<'_>, at: &Target, kind: Kind, name: &str) -> Answer {
        let replace = call.request.method() == Method::PUT;
        let input = match records::input(kind, call.request.body()) {
            Ok(input) => input,
            Err(Refused::Malformed(message)) => return Answer::malformed(&message),
            Err(Refused::Unsupported(what)) => {
                return Answer::unsupported(&format!(
                    "Azure Double doesn't implement a record set with {what}."
                ));
            }
        };
        let conditions = Conditions::of(call.request);
        let key = at.key();
        let record = records::key(kind, name);
        loop {
            let Some(entry) = self.find(&key) else {
                return self.zone_missing(at);
            };
            let existing = entry.value.records.get(&record);
            if let Err(refused) = conditions.check(
                &format!("Record set {name}"),
                existing.map(|set| set.etag.as_str()),
            ) {
                return refused;
            }
            let set = match (existing, replace) {
                (None, false) => return at.record_missing(name),
                (Some(existing), false) => self.changed(existing, &input),
                (_, true) => self.replacement(&entry.value, existing, kind, name, &input),
            };
            let set = match set {
                Ok(set) => set,
                Err(refused) => return refused,
            };
            if let Some(what) = records::refuse(&set, existing, &entry.value.name_servers) {
                return Answer::unsupported(&format!(
                    "Azure Double doesn't implement {what}. No published source gives Azure DNS's answer to it, so Azure Double answers 501 and changes nothing."
                ));
            }
            let status = if existing.is_some() {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            let document = set.document(&entry.value.id, &entry.value.name);
            let mut zone = (*entry.value).clone();
            alias::store(&mut zone, &record, set);
            if self
                .zones
                .put(&key, zone, Precondition::Matches(entry.version))
                .is_ok()
            {
                return Answer::resource(status, document);
            }
        }
    }

    /// The record set that a `PUT` of `input` stores at `name` in `zone`, over `existing` if it's
    /// there.
    ///
    /// An alias takes its target's TTL, whether the request sends one or not, as the
    /// [`TestAliasRecordSet`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestAliasRecordSet.json)
    /// recording and Azure CLI's
    /// [alias recording](https://github.com/Azure/azure-cli/blob/5af7f6b7cc7c74fb9432db9b5f1718882d0b359f/src/azure-cli/azure/cli/command_modules/network/tests/latest/recordings/test_dns_alias.yaml)
    /// show. A `PUT` without a target makes an alias an ordinary record set again.
    fn replacement(
        &self,
        zone: &Zone,
        existing: Option<&RecordSet>,
        kind: Kind,
        name: &str,
        input: &Input,
    ) -> Result<RecordSet, Answer> {
        if !records::valid_name(name, &zone.name) {
            return Err(Answer::unsupported(&format!(
                "Azure Double doesn't implement the record set name '{name}'. It takes @, or labels of 1 to 63 letters, digits, underscores and hyphens, with * only as the first label, and at most 253 characters with the zone's name."
            )));
        }
        if existing.is_none() && zone.records.len() >= MAX_RECORD_SETS {
            return Err(Answer::unsupported(&format!(
                "Azure's default quota is {MAX_RECORD_SETS} record sets per public zone. No published source gives Azure DNS's answer to another, so Azure Double answers 501 and changes nothing."
            )));
        }
        if beside_cname(zone, kind, name) {
            return Err(Answer::unsupported(
                "A CNAME record set can't share its name with another record set. Azure DNS refuses such a record set, but no published source gives its status and error code, so Azure Double answers 501 and changes nothing.",
            ));
        }
        let (ttl, records, alias) = match input.target.as_deref() {
            Some(id) if !id.is_empty() => {
                if input.has_records() {
                    return Err(refused_alias("an alias record set that has records"));
                }
                let (alias, ttl) = alias::resolve(zone, &records::key(kind, name), kind, id)
                    .map_err(refused_alias)?;
                (ttl, kind.no_records(), Some(alias))
            }
            _ => {
                let Some(ttl) = input.ttl else {
                    return Err(Answer::malformed("A record set needs properties.TTL."));
                };
                let records = match (&input.records, kind) {
                    (Some(records), _) => records.clone(),
                    (None, Kind::Cname | Kind::Soa) => {
                        return Err(Answer::malformed(&format!(
                            "A record set of type {} needs properties.{}.",
                            kind.name(),
                            kind.property()
                        )));
                    }
                    (None, _) => kind.no_records(),
                };
                (ttl, records, None)
            }
        };
        Ok(RecordSet {
            kind,
            name: existing.map_or_else(|| name.to_owned(), |set| set.name.clone()),
            etag: self.identifier(),
            ttl,
            metadata: input.metadata.clone(),
            records,
            alias,
        })
    }

    /// The record set that a `PATCH` of `input` makes of `existing`. No source shows a `PATCH` that
    /// changes a `targetResource`, or the TTL or records of an alias, so each gets Azure Double's
    /// `501`. One that repeats the current values changes nothing there.
    fn changed(&self, existing: &RecordSet, input: &Input) -> Result<RecordSet, Answer> {
        let current = existing.alias.as_ref().map_or("", |alias| &alias.id);
        if input
            .target
            .as_ref()
            .is_some_and(|sent| !sent.eq_ignore_ascii_case(current))
        {
            return Err(refused_alias("a PATCH that changes a targetResource"));
        }
        if existing.alias.is_some()
            && (input.has_records() || input.ttl.is_some_and(|ttl| ttl != existing.ttl))
        {
            return Err(refused_alias(
                "a PATCH that changes the TTL or the records of an alias record set",
            ));
        }
        Ok(RecordSet {
            etag: self.identifier(),
            ttl: input.ttl.unwrap_or(existing.ttl),
            metadata: input.metadata.clone().or_else(|| existing.metadata.clone()),
            records: input
                .records
                .clone()
                .unwrap_or_else(|| existing.records.clone()),
            ..existing.clone()
        })
    }

    /// `RecordSets_Delete`: 200 when the record set existed and 204 when it didn't, as the
    /// specification describes. The apex NS and SOA record sets can't be deleted on their own, as
    /// Microsoft Learn says. The SOA record set's delete gets the `400` of the
    /// [`TestRecordSetSOA`](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetSOA.json)
    /// recording. No source gives Azure DNS's answer for the NS record set, so its delete gets
    /// Azure Double's `501`.
    fn delete_record(&self, call: &Call<'_>, at: &Target, kind: Kind, name: &str) -> Answer {
        let conditions = Conditions::of(call.request);
        let key = at.key();
        let record = records::key(kind, name);
        loop {
            let Some(entry) = self.find(&key) else {
                return self.zone_missing(at);
            };
            match (name, kind) {
                ("@", Kind::Soa) => {
                    return Answer::refused(
                        StatusCode::BAD_REQUEST,
                        "BadRequest",
                        "RecordSets of type 'SOA' with name '@' cannot be deleted.",
                    );
                }
                ("@", Kind::Ns) => {
                    return Answer::unsupported(
                        "The zone's apex NS record set can't be deleted on its own. Azure DNS refuses the delete, but no published source gives its status and error code, so Azure Double answers 501 and changes nothing.",
                    );
                }
                _ => {}
            }
            let existing = entry.value.records.get(&record);
            if let Err(refused) = conditions.check(
                &format!("Record set {name}"),
                existing.map(|set| set.etag.as_str()),
            ) {
                return refused;
            }
            if existing.is_none() {
                return Answer::empty(StatusCode::NO_CONTENT);
            }
            let mut zone = (*entry.value).clone();
            alias::remove(&mut zone, &record);
            if self
                .zones
                .put(&key, zone, Precondition::Matches(entry.version))
                .is_ok()
            {
                return Answer::empty(StatusCode::OK);
            }
        }
    }
}

/// Azure Double's `501` for an alias record set it doesn't serve, which `what` names.
fn refused_alias(what: &str) -> Answer {
    Answer::unsupported(&format!(
        "Azure Double doesn't implement {what}, so it answers 501 and changes nothing."
    ))
}

/// Whether a record set of `kind` named `name` would share its name with a CNAME record set, or be
/// a CNAME record set beside another type, which Microsoft Learn says DNS doesn't allow
/// (<https://learn.microsoft.com/en-us/azure/dns/dns-zones-records#cname-records>).
fn beside_cname(zone: &Zone, kind: Kind, name: &str) -> bool {
    zone.records.values().any(|set| {
        set.named(name) && set.kind != kind && (set.kind == Kind::Cname || kind == Kind::Cname)
    })
}

/// Azure Double's `501` for `If-None-Match: *` on a `PATCH` or `DELETE`. The specification defines
/// the header only for the two creates, and no source shows Azure DNS's answer elsewhere.
fn refuse_create_condition(request: &Request) -> Result<(), Answer> {
    let creates = !matches!(*request.method(), Method::PATCH | Method::DELETE);
    if creates || !Conditions::of(request).if_none_match {
        return Ok(());
    }
    Err(Answer::unsupported(&format!(
        "Azure Double doesn't implement If-None-Match: * on a {} for Azure DNS. The specification defines it only for a create.",
        request.method()
    )))
}

/// Whether `name` is a public zone's name by Microsoft Learn's
/// [naming rules](https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftnetwork):
/// 1 to 63 characters, in 2 to 34 labels of letters, digits, underscores and hyphens.
fn valid_zone_name(name: &str) -> bool {
    name.len() <= 63
        && (2..=34).contains(&name.split('.').count())
        && name.split('.').all(records::valid_label)
}

/// The answer to one request: a status, a JSON body unless it has none, and its headers.
#[derive(Clone, Debug)]
struct Answer {
    status: StatusCode,
    body: Option<Value>,
    headers: Vec<(&'static str, String)>,
    /// An answer another component already wrote, such as a refusal from the resource group.
    passed: Option<Arc<Response>>,
}

impl Answer {
    fn json(status: StatusCode, body: Value) -> Self {
        Self {
            status,
            body: Some(body),
            headers: Vec::new(),
            passed: None,
        }
    }

    /// A zone or record set, with its `etag` also in the `ETag` header.
    fn resource(status: StatusCode, body: Value) -> Self {
        let etag = body["etag"].as_str().unwrap_or_default().to_owned();
        Self::json(status, body).header("etag", &etag)
    }

    fn empty(status: StatusCode) -> Self {
        Self {
            status,
            body: None,
            headers: Vec::new(),
            passed: None,
        }
    }

    fn passed(response: Response) -> Self {
        Self {
            passed: Some(Arc::new(response)),
            ..Self::empty(StatusCode::OK)
        }
    }

    /// An error in the envelope Resource Manager and Azure Double's own refusals use.
    fn error(status: StatusCode, code: &str, message: &str) -> Self {
        Self {
            status,
            ..Self::passed(response::error(status, code, message))
        }
    }

    /// An error of Azure DNS itself, whose body the recordings show without an `error` wrapper.
    fn refused(status: StatusCode, code: &str, message: &str) -> Self {
        Self::json(status, json!({"code": code, "message": message}))
    }

    /// The 404 of a deleted zone or a missing record set, as the recorded `DnsZoneTest/Delete` and
    /// `RecordTest/ARecordOperationTest` sessions show it.
    fn not_found(message: &str) -> Self {
        Self::refused(StatusCode::NOT_FOUND, "NotFound", message)
    }

    /// Azure Double's own `501` for a request no source shows Azure DNS's answer to.
    fn unsupported(message: &str) -> Self {
        Self::error(StatusCode::NOT_IMPLEMENTED, "NotImplemented", message)
    }

    /// A body that isn't the JSON the operation takes, as `what` describes it. No source shows
    /// Azure DNS's answer.
    fn malformed(what: &str) -> Self {
        Self::unsupported(&format!(
            "{what} No published source gives Azure DNS's answer to such a body, so Azure Double answers 501 and changes nothing."
        ))
    }

    fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }

    fn response(&self) -> Response {
        if let Some(passed) = &self.passed {
            let mut response = Response::new(passed.body().clone());
            *response.status_mut() = passed.status();
            *response.headers_mut() = passed.headers().clone();
            return response;
        }
        let mut response = if let Some(body) = &self.body {
            response::json(self.status, body)
        } else {
            let mut response = Response::new(Bytes::new());
            *response.status_mut() = self.status;
            response
        };
        for (name, value) in &self.headers {
            if let Ok(value) = HeaderValue::from_str(value) {
                response.headers_mut().insert(*name, value);
            }
        }
        response
    }
}

#[cfg(test)]
mod route_tests;
#[cfg(test)]
mod tests {
    use azure_double_provider::http::{self, StatusCode};
    use azure_double_provider::registry::{ResourceTypes, Scope, Target};
    use azure_double_provider::{Bytes, Origins};

    use serde_json::json;

    use super::{Conditions, Operation, name_servers, valid_zone_name, zone_input, zone_update};

    /// Each route names the operation it answers in the pinned specification, except the delete's
    /// two links, which no published operation defines.
    #[test]
    fn each_route_names_the_operation_it_answers() {
        let named: Vec<Option<&str>> = Operation::routes()
            .iter()
            .map(|route| route.operation)
            .collect();
        assert_eq!(
            named,
            [
                Some("Zones_CreateOrUpdate"),
                Some("Zones_Get"),
                Some("Zones_Update"),
                Some("Zones_Delete"),
                Some("Zones_ListByResourceGroup"),
                Some("Zones_List"),
                Some("RecordSets_ListByDnsZone"),
                Some("RecordSets_ListAllByDnsZone"),
                Some("RecordSets_ListByType"),
                Some("RecordSets_CreateOrUpdate"),
                Some("RecordSets_Update"),
                Some("RecordSets_Get"),
                Some("RecordSets_Delete"),
                Some("DnsResourceReference_GetByTargetResources"),
                None,
                None,
            ]
        );
    }

    /// The resource type table reads the zone routes as `Microsoft.Network/dnsZones` and leaves
    /// out the record set routes, whose type segment is a capture.
    #[test]
    fn the_zone_routes_serve_the_zone_type() {
        let types = ResourceTypes::new(&[("dns", Operation::routes())]).expect("one service");
        let zone = types
            .find(
                "Microsoft.Network/dnsZones",
                Scope::ResourceGroup,
                Target::Resource,
                &http::Method::PUT,
            )
            .expect("the zone type");
        assert_eq!(zone.routes, ["dns-zone-create-or-update"]);
        assert!(
            types
                .find(
                    "Microsoft.Network/dnszones",
                    Scope::Subscription,
                    Target::Collection,
                    &http::Method::GET,
                )
                .is_some()
        );
    }

    #[test]
    fn name_servers_end_in_a_dot_under_the_service_name() {
        let servers = name_servers(&Origins::default());
        assert_eq!(servers.len(), 4);
        assert!(
            servers
                .iter()
                .all(|server| server.ends_with(".dns.azure-double.localhost.")),
            "{servers:?}"
        );
    }

    #[test]
    fn a_zone_is_public_and_global() {
        zone_input(br#"{"location":"global","tags":{"env":"test"}}"#).expect("accepted");
        zone_input(br#"{"location":"Global","properties":{"zoneType":"Public"}}"#)
            .expect("accepted");
        zone_input(br#"{"location":"global","sku":null,"properties":{"zoneType":null,"x":null}}"#)
            .expect("accepted");
        for refused in [
            r#"{"location":"westus"}"#,
            r#"{"location":"global","properties":{"zoneType":"Private"}}"#,
            r#"{"location":"global","sku":{}}"#,
            "[]",
            "{}",
            r#"{"location":5}"#,
            r#"{"location":"global","tags":{"env":1}}"#,
            r#"{"location":"global","properties":{"zoneType":5}}"#,
            r#"{"location":"global","properties":{"resolutionVirtualNetworks":{}}}"#,
        ] {
            let answer = zone_input(refused.as_bytes()).expect_err("refused");
            assert_eq!(answer.status, StatusCode::NOT_IMPLEMENTED, "{refused}");
        }
    }

    fn conditions(method: &str, headers: &[(&str, &str)]) -> Conditions {
        let mut request = http::Request::builder().method(method);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        Conditions::of(&request.body(Bytes::new()).expect("a request"))
    }

    #[test]
    fn conditions_hold_only_for_the_current_etag_or_an_absent_resource() {
        let status = |conditions: &Conditions, current| {
            conditions
                .check("Zone contoso.example", current)
                .map_or_else(|refused| refused.status, |()| StatusCode::OK)
        };
        let (ok, failed) = (StatusCode::OK, StatusCode::PRECONDITION_FAILED);
        let unknown = StatusCode::NOT_IMPLEMENTED;
        for (method, headers, absent, current, changed) in [
            ("PUT", &[][..], ok, ok, ok),
            ("PUT", &[("If-Match", "\"e1\"")], unknown, ok, failed),
            ("DELETE", &[("If-Match", "\"e1\"")], unknown, ok, failed),
            ("PATCH", &[("If-Match", "\"e1\"")], unknown, ok, unknown),
            ("PATCH", &[("If-Match", "*")], unknown, ok, ok),
            ("PUT", &[("If-None-Match", "*")], ok, failed, failed),
            ("PUT", &[("If-None-Match", "\"e1\"")], ok, ok, ok),
        ] {
            let conditions = conditions(method, headers);
            assert_eq!(status(&conditions, None), absent, "{method} {headers:?}");
            assert_eq!(
                status(&conditions, Some("e1")),
                current,
                "{method} {headers:?}"
            );
            assert_eq!(
                status(&conditions, Some("e2")),
                changed,
                "{method} {headers:?}"
            );
        }
    }

    #[test]
    fn a_zone_name_has_two_to_34_labels_in_63_characters() {
        let long = format!("{}.example", "a".repeat(55));
        let labels = ["a"; 32].join(".");
        for valid in ["contoso.example", "_x-1.Example", &long, &labels] {
            assert!(valid_zone_name(valid), "{valid}");
        }
        let too_long = format!("a{long}");
        for refused in [
            "",
            "example",
            "contoso.example.",
            "a..b",
            "a/b.example",
            "*.example",
            &too_long,
        ] {
            assert!(!valid_zone_name(refused), "{refused}");
        }
    }

    #[test]
    fn a_zone_update_takes_tags_alone() {
        let tags = zone_update(br#"{"tags": {"env": "dev"}, "location": null}"#);
        assert_eq!(tags.expect("tags"), json!({"env": "dev"}));
        assert_eq!(zone_update(br#"{"tags": {}}"#).expect("tags"), json!({}));
        for body in [
            "",
            "[]",
            "null",
            "{}",
            r#"{"tags": null}"#,
            r#"{"tags": []}"#,
            r#"{"tags": {"env": 1}}"#,
            r#"{"tags": {}, "location": "global"}"#,
        ] {
            assert!(zone_update(body.as_bytes()).is_err(), "{body}");
        }
    }
}
