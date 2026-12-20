//! Every transport a service's released clients use is inventoried. Discovery lists, for each
//! client it analyzed, the transports the client can use on each plane, so a protocol no earlier
//! run has seen is found by reading the client rather than from a fixed list. Each call shape a
//! client sends travels over a transport in its own inventory, and each operation the scope
//! gives this service travels over a transport some analyzed client lists for its plane.
use crate::{
    Defect, defect,
    scope::{items, pinned, protocol, text},
    sources::web,
};
use serde_json::Value;

/// Whether `client`'s inventory lists `wanted` on `plane`, or on any plane when `plane` is none.
fn lists(client: &Value, wanted: &str, plane: Option<&str>) -> bool {
    items(client, "transports").iter().any(|transport| {
        text(transport, "protocol") == wanted
            && plane.is_none_or(|plane| text(transport, "plane") == plane)
    })
}

/// Whether `source` is a citation someone can follow: an `https://` URL with a host, by the
/// syntax [`web`] checks, or a file and line in `client`'s repository, as a call shape cites one,
/// when `client` names its repository.
pub(crate) fn cited(source: &str, client: &Value) -> bool {
    let named = web(source);
    let (repository, commit) = (text(client, "repository"), text(client, "commit"));
    named || !repository.trim().is_empty() && pinned(source, repository, commit)
}

/// A defect for each transport that cites a source no one can follow, for each call shape whose
/// protocol its client's inventory leaves out, and for each scope operation this service answers
/// whose protocol and plane no analyzed client lists. A client without an inventory already fails
/// the schema, so its own transports and calls add no defect here.
pub(crate) fn inventoried(discovery: &Value, scope: Option<&Value>) -> Vec<Defect> {
    let clients = items(discovery, "clients");
    let mut defects = Vec::new();
    for client in clients {
        if client.get("transports").is_none() {
            continue;
        }
        let name = &client["client"];
        for transport in items(client, "transports") {
            let uncited: Vec<&str> = items(transport, "sources")
                .iter()
                .filter_map(Value::as_str)
                .filter(|source| !cited(source, client))
                .collect();
            if !uncited.is_empty() {
                defects.push(defect(
                    "transport-unsourced",
                    format!(
                        "{} {}: {} on the {} plane cites {}; cite an https:// URL with a host, \
                         or the file and line in the client's repository",
                        text(name, "package"),
                        text(name, "version"),
                        text(transport, "protocol"),
                        text(transport, "plane"),
                        uncited
                            .iter()
                            .map(|source| format!("`{source}`"))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ));
            }
        }
        for call in items(client, "call_shapes") {
            let wanted = protocol(call);
            if !lists(client, wanted, None) {
                defects.push(defect(
                    "transport-uninventoried",
                    format!(
                        "{} {}: `{}` is sent over {wanted}, which its transports don't list",
                        text(name, "package"),
                        text(name, "version"),
                        text(call, "operation"),
                    ),
                ));
            }
        }
    }
    let Some(scope) = scope else {
        return defects;
    };
    // A client without an inventory already fails the schema; its operations would only repeat
    // that defect.
    if clients
        .iter()
        .any(|client| client.get("transports").is_none())
    {
        return defects;
    }
    for operation in items(scope, "operations") {
        if !text(operation, "provided_by").trim().is_empty() {
            continue;
        }
        let wanted = protocol(operation);
        let plane = text(operation, "plane");
        if !clients
            .iter()
            .any(|client| lists(client, wanted, Some(plane)))
        {
            defects.push(defect(
                "transport-uninventoried",
                format!(
                    "{}: no analyzed client lists {wanted} on the {plane} plane",
                    text(operation, "name"),
                ),
            ));
        }
    }
    defects
}

/// Whether `a` and `b` name the same released client: the same package at the same version.
pub(crate) fn same_client(a: &Value, b: &Value) -> bool {
    text(a, "package") == text(b, "package") && text(a, "version") == text(b, "version")
}

/// A defect for each of `side`'s `clients` that the inventory `entries` lists other than exactly
/// once, and for each entry whose client isn't one of `clients`. Publication and the update's
/// comparison apply the same rule, so a published inventory is one the next comparison accepts.
pub(crate) fn covered(side: &str, clients: &[Value], entries: &[Value]) -> Vec<Defect> {
    let mut defects = Vec::new();
    for client in clients {
        let named = format!(
            "{side} {} {}",
            text(client, "package"),
            text(client, "version")
        );
        match entries
            .iter()
            .filter(|entry| same_client(&entry["client"], client))
            .count()
        {
            0 => defects.push(defect("transport-inventory-missing", named)),
            1 => {}
            _ => defects.push(defect("transport-inventory-duplicate", named)),
        }
    }
    for entry in entries {
        let listed = &entry["client"];
        if !clients.iter().any(|client| same_client(listed, client)) {
            defects.push(defect(
                "transport-inventory-mismatch",
                format!(
                    "{side} {} {} isn't one of the {side} clients",
                    text(listed, "package"),
                    text(listed, "version")
                ),
            ));
        }
    }
    defects
}

/// The inventory discovery recorded: each analyzed client with its transports.
fn discovered(discovery: &Value) -> Vec<Value> {
    items(discovery, "clients")
        .iter()
        .filter(|client| client.get("transports").is_some())
        .map(|client| serde_json::json!({ "client": client["client"], "transports": client["transports"] }))
        .collect()
}

/// The published result's `transports` is the inventory discovery recorded, entry for entry, one
/// to one, and lists each published client exactly once, so a later update run compares the
/// candidate's transports with what this build analyzed and accepts the inventory as its
/// baseline. A discovery that records one client twice has no single inventory to publish, so
/// its duplicate fails before the comparison, and no entry discovery recorded can stand for an
/// entry it didn't. A run that started before contract 15 passes publication no discovery and
/// publishes no inventory.
pub(crate) fn published(contract: u8, result: &Value, discovery: Option<&Value>) -> Vec<Defect> {
    if contract < 15 {
        return Vec::new();
    }
    let Some(discovery) = discovery else {
        return vec![defect("input-missing", "discover-behavior")];
    };
    let expected = discovered(discovery);
    let recorded = items(result, "transports");
    let mut defects = covered("published", items(&result["versions"], "clients"), recorded);
    for (index, entry) in expected.iter().enumerate() {
        let client = &entry["client"];
        let first = expected
            .iter()
            .position(|other| same_client(&other["client"], client));
        if first == Some(index)
            && expected[index + 1..]
                .iter()
                .any(|other| same_client(&other["client"], client))
        {
            defects.push(defect(
                "transport-inventory-duplicate",
                format!(
                    "discovered {} {}",
                    text(client, "package"),
                    text(client, "version")
                ),
            ));
        }
    }
    let mut unmatched: Vec<&Value> = recorded.iter().collect();
    let matches = expected.iter().all(|entry| {
        unmatched
            .iter()
            .position(|found| *found == entry)
            .map(|index| unmatched.remove(index))
            .is_some()
    }) && unmatched.is_empty();
    if !matches {
        defects.push(defect(
            "transports-mismatch",
            "the published transports differ from the inventory discovery recorded",
        ));
    }
    defects
}

/// A transport variant's identity: its plane, protocol, version and default ports, so native
/// AMQP on 5671 and AMQP over web sockets on 443 are two variants, as are HTTP/1.1 and HTTP/2.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Variant<'v> {
    pub(crate) plane: &'v str,
    pub(crate) protocol: &'v str,
    pub(crate) version: &'v str,
    pub(crate) ports: Vec<u64>,
}

impl<'v> Variant<'v> {
    /// The variant an inventory entry, a `left_out` entry, or a `transport` change names.
    pub(crate) fn of(entry: &'v Value) -> Self {
        let mut ports: Vec<u64> = items(entry, "ports")
            .iter()
            .filter_map(Value::as_u64)
            .collect();
        ports.sort_unstable();
        Self {
            plane: text(entry, "plane"),
            protocol: text(entry, "protocol"),
            version: text(entry, "version"),
            ports,
        }
    }

    /// The variant as a diagnostic names it.
    pub(crate) fn named(&self) -> String {
        let ports: Vec<String> = self.ports.iter().map(u64::to_string).collect();
        let ports = if ports.is_empty() {
            "no default port".to_owned()
        } else {
            format!("port {}", ports.join(", "))
        };
        format!(
            "{} on the {} plane, version {}, {ports}",
            self.protocol, self.plane, self.version
        )
    }
}
