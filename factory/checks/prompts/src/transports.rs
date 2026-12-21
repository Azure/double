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
