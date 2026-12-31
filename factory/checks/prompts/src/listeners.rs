//! The build records a listener for each protocol an implemented scenario speaks the way the
//! released client expects it: on the protocol's standard port, under the service's own name, and
//! over TLS with the development certificate when the client requires it, and either way when TLS
//! is optional. The check validates those records against discovery; acceptance exercises the
//! product itself. From contract 53 a protocol needs a listener exactly when its entry in the
//! protocol registry, `factory/protocols.yaml`, requires one, and the build records none for any
//! other; before it, a protocol with no default network port, such as a local command, needs none,
//! and neither does a protocol the emulator's server doesn't speak, because every operation the
//! service answers in it sets `served_in`. A scenario whose tests need privileges, such as
//! mounting a file system, records the runner that has them; acceptance doesn't select a runner
//! from that record.
use crate::{
    Defect,
    crates::served_outside,
    defect,
    late::commit_id,
    protocols::{PATH, Protocols},
    registry::Registry,
    scope::{items, matching, protocol, text},
    transports,
};
use azure_double_cloud::{DEFAULT_SUFFIX, dns_name};
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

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

/// The protocol registry at the build's `commit`, or the defect that says why it can't be read:
/// none for a malformed commit ID, which the schema reports, so Git is never given one.
fn registered_at(root: &Path, commit: &str) -> Result<Protocols, Option<Defect>> {
    if !commit_id(commit) {
        return Err(None);
    }
    match Protocols::at(root, commit) {
        Ok(Some(protocols)) => Ok(protocols),
        Ok(None) => Err(Some(defect(
            "protocol-registry-invalid",
            format!("{PATH} doesn't exist at {commit}"),
        ))),
        Err(error) => Err(Some(defect("protocol-registry-invalid", error))),
    }
}

/// A defect for each protocol other than HTTP an implemented scenario speaks without a listener:
/// from contract 53, when `registered` gives the repository and the build's commit, each one whose
/// entry in the protocol registry at that commit requires a `listener`, with a
/// `protocol-registry-invalid` defect when that registry is missing or invalid and a
/// `protocol-unregistered` defect for a protocol it doesn't list; before it, each one unless the
/// protocol is [`served_outside`] the emulator's server, or every transport the clients list for
/// it has no default network port, such as a local command. From contract 53, also a listener of a
/// protocol whose entry requires none. Also a listener on a port no served transport of its
/// protocol lists, which a protocol whose clients list no port can never pass, under a name
/// outside the service's, or whose TLS setting differs from every served transport on that port;
/// and for each scenario over a mounted file system or a block device that names no runner. A
/// transport `left_out` names isn't served.
pub(crate) fn addressed(
    build: &Value,
    scenarios: Option<&Value>,
    scope: &Value,
    discovery: Option<&Value>,
    registry: &Registry,
    registered: Option<(&Path, &str)>,
) -> Vec<Defect> {
    let (Some(scenarios), Some(discovery)) = (scenarios, discovery) else {
        return Vec::new();
    };
    let mut defects = Vec::new();
    let covered = covered(build, scenarios, scope, discovery, registry);
    let spoken: BTreeSet<&str> = covered
        .iter()
        .map(|(_, operation)| protocol(operation))
        .filter(|spoken| {
            *spoken != "http" && (registered.is_some() || !served_outside(scope, spoken))
        })
        .collect();
    // From contract 53 the registry decides which protocols need a listener. A build whose
    // registry can't be read is reported once, and its spoken protocols are left unchecked.
    let mut unread = false;
    let listeners = items(build, "listeners");
    let protocols = match registered {
        Some((root, commit)) if !spoken.is_empty() || !listeners.is_empty() => {
            match registered_at(root, commit) {
                Ok(protocols) => Some(protocols),
                Err(invalid) => {
                    defects.extend(invalid);
                    unread = true;
                    None
                }
            }
        }
        _ => None,
    };
    let transports = transports::served(discovery);
    for wanted in spoken.iter().filter(|_| !unread) {
        let needs = if let Some(protocols) = &protocols {
            let Some(entry) = protocols.get(wanted) else {
                defects.push(defect(
                    "protocol-unregistered",
                    format!(
                        "{wanted}: an implemented scenario speaks it and {PATH} has no entry for \
                         it at the build's commit"
                    ),
                ));
                continue;
            };
            entry.listens()
        } else {
            let listed: Vec<&&Value> = transports
                .iter()
                .filter(|transport| text(transport, "protocol") == *wanted)
                .collect();
            listed.is_empty()
                || !listed
                    .iter()
                    .all(|transport| items(transport, "ports").is_empty())
        };
        if needs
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
        let wanted = text(listener, "protocol");
        let entry = protocols
            .as_ref()
            .and_then(|protocols| protocols.get(wanted));
        if entry.is_some_and(|entry| !entry.listens()) {
            defects.push(defect(
                "listener-not-required",
                format!("{wanted}: its entry in {PATH} requires no listener, so record none"),
            ));
            continue;
        }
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
