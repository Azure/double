//! The build records a listener for each protocol an implemented scenario speaks the way the
//! released client expects it: on the protocol's standard port, under the service's own name, and
//! over TLS with the development certificate when the client requires it, and either way when TLS
//! is optional. The check validates
//! those records against discovery; acceptance exercises the product itself. A protocol with no default network
//! port, such as a local command, needs no listener, and neither does a protocol the emulator's
//! server doesn't speak, because every operation the service answers in it sets `served_in`. A scenario whose tests need privileges, such
//! as mounting a file system, records the runner that has them; acceptance doesn't select a
//! runner from that record.
use crate::{
    Defect,
    crates::served_outside,
    defect,
    registry::Registry,
    scope::{items, matching, protocol, text},
    transports,
};
use azure_double_cloud::{DEFAULT_SUFFIX, dns_name};
use serde_json::Value;
use std::collections::BTreeSet;

/// The discovered operations that the implemented build scenarios cover, each with the build
/// scenario's entry. A scenario covers scope operations by name; each this service answers is
/// joined to its discovered entry as scope joins it, by protocol and name, or for HTTP by method
/// and route, so an operation in another protocol that shares an ID isn't covered.
fn covered<'v>(
    build: &'v Value,
    scenarios: &'v Value,
    scope: &'v Value,
    discovery: &'v Value,
    registry: &Registry,
) -> Vec<(&'v Value, &'v Value)> {
    let operations = items(&discovery["contract"], "operations");
    let selected = items(scope, "operations");
    let mut found: Vec<(&Value, &Value)> = Vec::new();
    for entry in items(build, "scenarios") {
        if text(entry, "status") != "implemented" {
            continue;
        }
        let id = text(entry, "id");
        let Some(scenario) = items(scenarios, "scenarios")
            .iter()
            .find(|scenario| text(&scenario["case"], "id") == id)
        else {
            continue;
        };
        let covers: Vec<&str> = items(scenario, "covers")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for chosen in selected.iter().filter(|chosen| {
            covers.contains(&text(chosen, "name"))
                && crate::external::provider(chosen, Some(discovery), registry).is_none()
        }) {
            if let Some(operation) = matching(chosen, operations, "operation_id")
                && !found.iter().any(|(seen, known)| {
                    std::ptr::eq(*seen, entry) && std::ptr::eq(*known, operation)
                })
            {
                found.push((entry, operation));
            }
        }
    }
    found
}

/// A defect for each protocol other than HTTP an implemented scenario speaks without a listener,
/// unless the protocol is [`served_outside`] the emulator's server, or every transport the clients list for it has no default network port, such as a local
/// command; a listener on a port no served transport of its protocol lists, which a protocol
/// whose clients list no port can never pass, under a name outside the service's, or whose TLS
/// setting differs from every served transport on that port; and for each scenario over a
/// mounted file system or a block device that names no runner. A transport `left_out` names
/// isn't served.
pub(crate) fn addressed(
    build: &Value,
    scenarios: Option<&Value>,
    scope: &Value,
    discovery: Option<&Value>,
    registry: &Registry,
) -> Vec<Defect> {
    let (Some(scenarios), Some(discovery)) = (scenarios, discovery) else {
        return Vec::new();
    };
    let mut defects = Vec::new();
    let covered = covered(build, scenarios, scope, discovery, registry);
    let spoken: BTreeSet<&str> = covered
        .iter()
        .map(|(_, operation)| protocol(operation))
        .filter(|spoken| *spoken != "http" && !served_outside(scope, spoken))
        .collect();
    let transports = transports::served(discovery);
    let listeners = items(build, "listeners");
    for wanted in &spoken {
        let listed: Vec<&&Value> = transports
            .iter()
            .filter(|transport| text(transport, "protocol") == *wanted)
            .collect();
        let portless = !listed.is_empty()
            && listed
                .iter()
                .all(|transport| items(transport, "ports").is_empty());
        if !portless
            && !listeners
                .iter()
                .any(|listener| text(listener, "protocol") == *wanted)
        {
            defects.push(defect(
                "listener-missing",
                format!("{wanted}: an implemented scenario speaks it and no listener serves it"),
            ));
        }
    }
    let short = registry.serving(text(scenarios, "service"));
    for listener in listeners {
        defects.extend(served_by(listener, &transports, short));
    }
    let mut named = BTreeSet::new();
    for (entry, operation) in covered {
        let id = text(entry, "id");
        let privileged = ["mount", "block"].contains(&text(operation, "interaction"));
        if privileged && text(entry, "runner").trim().is_empty() && named.insert(id) {
            defects.push(defect(
                "privileged-runner-missing",
                format!(
                    "{id}: `{}` is a {}; name the runner that can run its tests",
                    text(operation, "operation_id"),
                    text(operation, "interaction"),
                ),
            ));
        }
    }
    defects
}

/// A defect for `listener` when no served transport of its protocol lists its port, when its
/// name isn't a hostname or is outside the service's, or when no transport on that port allows its
/// TLS setting. A transport whose `tls` is `required` allows only TLS, one whose `tls` is `none`
/// allows only a plain listener, and one whose `tls` is `optional` allows either. The port and the
/// TLS setting come from the same transport, so a client that connects to that port finds the
/// security it expects there.
fn served_by(listener: &Value, transports: &[&Value], short: Option<&str>) -> Vec<Defect> {
    let mut defects = Vec::new();
    let wanted = text(listener, "protocol");
    let listed: Vec<&&Value> = transports
        .iter()
        .filter(|transport| text(transport, "protocol") == wanted)
        .collect();
    let port = listener["port"].as_u64().unwrap_or_default();
    let at_port: Vec<&&Value> = listed
        .iter()
        .copied()
        .filter(|transport| {
            items(transport, "ports")
                .iter()
                .any(|given| given.as_u64() == Some(port))
        })
        .collect();
    if at_port.is_empty() {
        defects.push(defect(
            "listener-port",
            format!("{wanted}: port {port} isn't a default port a client lists for it"),
        ));
    }
    let host = text(listener, "host");
    if !dns_name(host) {
        defects.push(defect(
            "listener-host",
            format!("{wanted}: {host} isn't a hostname"),
        ));
    } else if let Some(short) = short {
        let host = host.to_ascii_lowercase();
        let name = format!("{short}.{DEFAULT_SUFFIX}");
        if host != name && !host.ends_with(&format!(".{name}")) {
            defects.push(defect(
                "listener-host",
                format!("{wanted}: {host} isn't {name} or a name under it"),
            ));
        }
    }
    let tls = listener["tls"].as_bool() == Some(true);
    let matched = at_port
        .iter()
        .any(|transport| match text(transport, "tls") {
            "required" => tls,
            "none" => !tls,
            "optional" => true,
            _ => false,
        });
    if !at_port.is_empty() && !matched {
        defects.push(defect(
            "listener-tls",
            if tls {
                format!(
                    "{wanted}: clients connect to port {port} without TLS, so the listener \
                     serves none"
                )
            } else {
                format!(
                    "{wanted}: clients require TLS on port {port}, so the listener \
                     serves TLS"
                )
            },
        ));
    }
    defects
}
