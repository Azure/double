//! Checks the arguments `start` reads and groups its services onto listeners.

use std::ffi::OsString;
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use azure_double_provider::cloud::{CloudProfile, DEFAULT_SUFFIX};
use azure_double_provider::registry::Protocol;
use azure_double_provider::{Host, usage_error};
use azure_double_tls::is_served_name;

use super::super::addressing::{default_host, name_suffix};
use super::managed_identity::{self, HttpOrigin};
use super::origin::{HostCertificateFiles, TlsOrigin};
use super::{Arguments, HELP_COMMAND, Service, usage_problem};

/// One listener `start` runs.
pub(super) struct ListenerPlan {
    /// The port it listens on. Port 0 lets the operating system pick a free port.
    pub(super) port: u16,
    /// The services it serves, by their indexes in the inventory, in that order.
    pub(super) services: Vec<usize>,
}

/// The listeners to run, once the arguments pass every check.
pub(super) struct Plan {
    pub(super) inventory: Vec<Service>,
    pub(super) listeners: Vec<ListenerPlan>,
    /// Each service's origin with TLS, or `None` for a service without TLS, in inventory order.
    pub(super) origins: Vec<Option<TlsOrigin>>,
    /// The index of each service's listener, or `None` for an unselected optional service.
    pub(super) listener_of: Vec<Option<usize>>,
    /// The option that chose each service's port, for messages, in inventory order.
    pub(super) chosen_by: Vec<&'static str>,
    pub(super) host_certificates: Vec<HostCertificateFiles>,
    /// The files `--trust-root` names, in order.
    pub(super) trust_roots: Vec<PathBuf>,
    /// The managed identity listener's origin, when it runs. Its listener follows `listeners`.
    pub(super) managed_identity: Option<HttpOrigin>,
    /// The App Service secret the operator chose, if any.
    pub(super) identity_header: Option<String>,
    pub(super) json: bool,
    /// The file `--request-log` names, if any.
    pub(super) request_log: Option<PathBuf>,
    /// The addresses `--bind` names, in order. Every listener in `listeners` but the portal's
    /// listens on each.
    pub(super) binds: Vec<IpAddr>,
    /// The address `--portal-bind` names, if any. The portal's listener listens on it in place of
    /// 127.0.0.1.
    pub(super) portal_bind: Option<IpAddr>,
    /// The services --service names. Empty starts every service.
    pub(super) services: Vec<String>,
    /// The tenant documents `--seed` names, in order.
    pub(super) seeds: Vec<PathBuf>,
    /// The cloud profile `--addressing` and `--name-suffix` choose.
    pub(super) cloud: CloudProfile,
}

/// Checks the arguments and plans the listeners, as [`plan_services`] does, then adds the managed
/// identity listener when an origin asks for it. That listener has a port of its own, and the
/// App Service secret option needs it.
pub(super) fn plan(mut arguments: Arguments) -> Result<Plan, io::Result<ExitCode>> {
    let managed_identity = arguments.managed_identity.take();
    let identity_header = arguments.identity_header.take();
    let services = std::mem::take(&mut arguments.services);
    if identity_header.is_some() && managed_identity.is_none() {
        return Err(usage_problem(&format!(
            "{} needs the {} listener. Choose its origin with {}.",
            managed_identity::HEADER_OPTION,
            managed_identity::LISTENER,
            managed_identity::ORIGIN_OPTION
        )));
    }
    let mut plan = plan_services(arguments)?;
    if let Some(origin) = &managed_identity
        && let Some(other) = plan
            .listeners
            .iter()
            .find(|listener| origin.port != 0 && listener.port == origin.port)
    {
        let problem = format!(
            "{} and {} both choose port",
            plan.chosen_by[other.services[0]],
            managed_identity::ORIGIN_OPTION
        );
        let port = OsString::from(origin.port.to_string());
        return Err(usage_error(&problem, &port, HELP_COMMAND));
    }
    plan.managed_identity = managed_identity;
    plan.identity_header = identity_header;
    plan.services = services;
    Ok(plan)
}

/// Checks that the arguments name one port for each service, names Azure Double serves, and
/// addresses that don't overlap, then puts each service on its own listener, except that HTTPS
/// services with the same port and different hosts share one. A service with neither a port nor
/// an origin option gets the origin its addressing gives it, if any. The plan it returns has no
/// managed identity listener.
fn plan_services(arguments: Arguments) -> Result<Plan, io::Result<ExitCode>> {
    let Arguments {
        inventory,
        ports,
        origins,
        host_certificates,
        trust_roots,
        json,
        request_log,
        binds,
        seeds,
        portal_bind,
        addressing,
        ..
    } = arguments;
    let cloud = addressing
        .profile()
        .map_err(|problem| usage_problem(&problem))?;
    let (origin_options, mut origins): (Vec<Option<&'static str>>, Vec<Option<TlsOrigin>>) =
        origins
            .into_iter()
            .map(|origin| {
                origin.map_or((None, None), |(option, origin)| {
                    (Some(option), Some(origin))
                })
            })
            .unzip();
    if let Some(problem) = origin_problem(
        &inventory,
        &ports,
        &origin_options,
        &origins,
        &host_certificates,
        name_suffix(&cloud),
    ) {
        return Err(usage_problem(&problem));
    }
    for (index, service) in inventory.iter().enumerate() {
        if ports[index].is_some() || origins[index].is_some() {
            continue;
        }
        if let Some(port) = service.port {
            origins[index] = default_host(&cloud, service.host)
                .and_then(|host| TlsOrigin::parse(&format!("https://{host}:{port}")));
        }
    }
    if !trust_roots.is_empty() && origins.iter().all(Option::is_none) {
        return Err(usage_problem(
            "--trust-root needs a TLS listener, since Azure Double records what to trust only \
             when it serves TLS. Choose one with an origin option, such as --graph-origin.",
        ));
    }
    let chosen_by: Vec<&'static str> = inventory
        .iter()
        .zip(&origin_options)
        .map(|(service, option)| option.unwrap_or(service.option))
        .collect();
    let (listeners, listener_of) = assign_listeners(&inventory, &ports, &origins, &chosen_by)?;
    if let Some(problem) = overlap(&binds) {
        return Err(usage_problem(&problem));
    }
    Ok(Plan {
        inventory,
        listeners,
        origins,
        listener_of,
        chosen_by,
        host_certificates,
        trust_roots,
        managed_identity: None,
        identity_header: None,
        json,
        request_log,
        binds,
        portal_bind,
        services: Vec::new(),
        seeds,
        cloud,
    })
}

/// The listeners, and the index of each service's listener in them.
type Assigned = (Vec<ListenerPlan>, Vec<Option<usize>>);

/// The listeners the services need, and the listener of each service: each service gets its own,
/// except that HTTPS services with the same port and different hosts share one. Opt-in listeners
/// have none without a port or an origin.
fn assign_listeners(
    inventory: &[Service],
    ports: &[Option<u16>],
    origins: &[Option<TlsOrigin>],
    chosen_by: &[&'static str],
) -> Result<Assigned, io::Result<ExitCode>> {
    let mut listeners: Vec<ListenerPlan> = Vec::new();
    let mut listener_of = Vec::with_capacity(inventory.len());
    for (index, (service, &port)) in inventory.iter().zip(ports).enumerate() {
        let origin = origins[index].as_ref();
        let Some(port) = origin.map(|origin| origin.port).or(port).or(service.port) else {
            listener_of.push(None);
            continue;
        };
        let shared = listeners
            .iter()
            .position(|listener| port != 0 && listener.port == port);
        let Some(at) = shared else {
            listener_of.push(Some(listeners.len()));
            listeners.push(ListenerPlan {
                port,
                services: vec![index],
            });
            continue;
        };
        let others = &listeners[at].services;
        let problem = match origin {
            Some(origin)
                if origins[others[0]].is_some()
                    && [index, others[0]]
                        .iter()
                        .all(|&service| inventory[service].protocol == Protocol::Http) =>
            {
                others.iter().find_map(|&other| {
                    let theirs = origins[other].as_ref()?;
                    (origin.host == theirs.host).then(|| {
                        let name = &origin.host;
                        format!(
                            "{} and {} both serve {name} on port",
                            chosen_by[other], chosen_by[index]
                        )
                    })
                })
            }
            _ => Some(format!(
                "{} and {} both choose port",
                chosen_by[others[0]], chosen_by[index]
            )),
        };
        if let Some(problem) = problem {
            let port = OsString::from(port.to_string());
            return Err(usage_error(&problem, &port, HELP_COMMAND));
        }
        listeners[at].services.push(index);
        listener_of.push(Some(at));
    }
    Ok((listeners, listener_of))
}

/// Why the origin options can't serve their services, if they can't: an origin option and a port
/// option both set one listener, a host certificate has no HTTPS listener to serve it on, or an
/// origin or a host certificate names a host Azure Double doesn't serve. Azure Double serves
/// `localhost`, `127.0.0.1` as an origin, and names under the name suffix `suffix`, and the
/// installation root certifies each of them. The Key Vault origin may be a wildcard, such as
/// `https://*.vault.azure-double.localhost`, under which the vault answers at the name its
/// configuration gives it, as each vault has its own name under `vault.azure.net` in the public
/// cloud. So may the origin of a stream listener, whose provider reads the name a client uses from
/// its own protocol. The server routes requests to every other listener by name, so their origins
/// are concrete.
fn origin_problem(
    inventory: &[Service],
    ports: &[Option<u16>],
    origin_options: &[Option<&'static str>],
    origins: &[Option<TlsOrigin>],
    host_certificates: &[HostCertificateFiles],
    suffix: &str,
) -> Option<String> {
    for (service, (port, option)) in inventory.iter().zip(ports.iter().zip(origin_options)) {
        if let (Some(_), Some(option)) = (port, option) {
            return Some(format!(
                "{} and {option} both set the {} listener. Use one of them.",
                service.option, service.listener
            ));
        }
    }
    if !host_certificates.is_empty() && origins.iter().all(Option::is_none) {
        return Some(
            "--host-certificate needs a TLS listener to serve it on. Choose one with an origin \
             option, such as --graph-origin."
                .to_owned(),
        );
    }
    for (service, origin) in inventory.iter().zip(origins) {
        let Some(origin) = origin else { continue };
        let wildcard = origin.host.starts_with("*.");
        let label = wildcard_label(service);
        if let Some(label) = label
            && origin
                .host
                .strip_prefix("*.")
                .is_some_and(|rest| rest.eq_ignore_ascii_case(suffix))
        {
            let scheme = service.protocol.scheme(true);
            let port = shown_port(service, origin);
            return Some(format!(
                "The {} origin {} would cover every name under {suffix}, the name suffix, \
                 including the other services' names. Use {scheme}://*.{label}.{suffix}{port} instead.",
                service.listener, origin.given
            ));
        }
        let served = origin.host == "127.0.0.1" || is_served_name(&origin.host, suffix);
        let refused_wildcard = wildcard && label.is_none();
        if !served || refused_wildcard {
            let instead = if refused_wildcard {
                None
            } else {
                name_under_suffix(&origin.host, suffix)
            };
            let instead = instead.map_or_else(String::new, |host| {
                let scheme = service.protocol.scheme(true);
                let port = shown_port(service, origin);
                format!(" Use {scheme}://{host}{port} instead.")
            });
            return Some(format!(
                "The {} origin {} must use localhost, 127.0.0.1, or a name under {suffix}, the \
                 name suffix.{instead}",
                service.listener, origin.given
            ));
        }
    }
    if let Some(files) = host_certificates
        .iter()
        .find(|files| !is_served_name(&files.name, suffix))
    {
        let instead = name_under_suffix(&files.name, suffix)
            .map_or_else(String::new, |name| format!(" Use {name} instead."));
        return Some(format!(
            "--host-certificate name {} must be localhost or a name under {suffix}, the name \
             suffix.{instead}",
            files.name
        ));
    }
    None
}

/// The label under the name suffix for a wildcard origin of `service`, if its origin can be a
/// wildcard: `vault` for Key Vault, and the origin option's name for a stream listener, such as
/// `service-bus` for `--service-bus-origin`.
fn wildcard_label(service: &Service) -> Option<&'static str> {
    match service.protocol {
        Protocol::Stream { .. } => service.origin?.strip_prefix("--")?.strip_suffix("-origin"),
        Protocol::Http => (service.host == Host::KeyVault).then_some("vault"),
    }
}

/// The port of `origin` as an address shows it, with its colon: nothing for port 443 on HTTPS,
/// the only scheme here with a default port.
fn shown_port(service: &Service, origin: &TlsOrigin) -> String {
    if service.protocol == Protocol::Http && origin.port == 443 {
        String::new()
    } else {
        format!(":{}", origin.port)
    }
}

/// The name under the name suffix `suffix` that takes the place of `name`, a name under
/// `.localhost` that Azure Double doesn't serve, if one does: its labels before `.localhost`, or
/// before the default suffix, then `suffix`. For `*.vault.localhost` it's
/// `*.vault.azure-double.localhost` under the default suffix.
fn name_under_suffix(name: &str, suffix: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    let labels = name
        .strip_suffix(DEFAULT_SUFFIX)
        .and_then(|labels| labels.strip_suffix('.'))
        .or_else(|| name.strip_suffix(".localhost"))
        .filter(|labels| !labels.is_empty() && *labels != "*" && name != suffix)?;
    let instead = format!("{labels}.{suffix}");
    is_served_name(&instead, suffix).then_some(instead)
}

/// Why two of the addresses `--bind` names can't both be bound, if any two can't. A listener binds
/// each address on one port, and the operating system refuses a second socket on an address and
/// port that one already covers. An unspecified address, such as `0.0.0.0`, covers every address
/// of its family, but not the other family, since each IPv6 socket accepts only IPv6 connections.
fn overlap(binds: &[IpAddr]) -> Option<String> {
    for (at, first) in binds.iter().enumerate() {
        for second in &binds[at + 1..] {
            if first == second {
                return Some(format!("--bind {first} is given twice."));
            }
            if first.is_ipv4() != second.is_ipv4() {
                continue;
            }
            let (every, covered) = match (first.is_unspecified(), second.is_unspecified()) {
                (true, _) => (first, second),
                (_, true) => (second, first),
                _ => continue,
            };
            let family = if every.is_ipv4() { "IPv4" } else { "IPv6" };
            return Some(format!(
                "--bind {every} covers --bind {covered}, since {every} is every {family} address \
                 on this machine. Give only one of them."
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::overlap;

    fn addresses(list: &[&str]) -> Vec<IpAddr> {
        list.iter()
            .map(|address| address.parse().expect("an IP address"))
            .collect()
    }

    // Each IPv6 socket accepts only IPv6 connections, so an unspecified address covers only its own
    // family.
    #[test]
    fn only_a_repeated_address_or_an_unspecified_one_of_its_family_overlaps() {
        assert_eq!(overlap(&addresses(&["0.0.0.0", "::"])), None);
        assert_eq!(
            overlap(&addresses(&["127.0.0.2", "127.0.0.3", "::1"])),
            None
        );
        assert_eq!(overlap(&addresses(&["0.0.0.0", "::1"])), None);

        assert_eq!(
            overlap(&addresses(&["::1", "127.0.0.2", "::1"])).as_deref(),
            Some("--bind ::1 is given twice.")
        );
        assert_eq!(
            overlap(&addresses(&["127.0.0.2", "0.0.0.0"])).as_deref(),
            Some(
                "--bind 0.0.0.0 covers --bind 127.0.0.2, since 0.0.0.0 is every IPv4 address on \
                 this machine. Give only one of them."
            )
        );
    }
}
