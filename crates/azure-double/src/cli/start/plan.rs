//! Checks the arguments `start` reads and groups its services onto listeners.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use azure_double_provider::{Host, usage_error};
use azure_double_tls::{authority_leaf_covers, host_matches, is_local_dns_name};

use super::managed_identity::{self, HttpOrigin};
use super::origin::{HostCertificateFiles, HttpsOrigin};
use super::{AUTHORITY_DISCOVERY_HOST, Arguments, HELP_COMMAND, SERVICES, usage_problem};

/// One listener `start` runs.
pub(super) struct ListenerPlan {
    /// The port it listens on. Port 0 lets the operating system pick a free port.
    pub(super) port: u16,
    /// The services it serves, by their indexes in [`SERVICES`], in that order.
    pub(super) services: Vec<usize>,
}

/// The listeners to run, once the arguments pass every check.
pub(super) struct Plan {
    pub(super) listeners: Vec<ListenerPlan>,
    /// Each service's HTTPS origin, or `None` for a service on plain HTTP, in [`SERVICES`] order.
    pub(super) origins: Vec<Option<HttpsOrigin>>,
    /// The index in `listeners` of each service's listener, in [`SERVICES`] order.
    pub(super) listener_of: Vec<usize>,
    /// The option that chose each service's port, for messages, in [`SERVICES`] order.
    pub(super) chosen_by: Vec<&'static str>,
    pub(super) host_certificates: Vec<HostCertificateFiles>,
    /// The managed identity listener's origin, when it runs. Its listener follows `listeners`.
    pub(super) managed_identity: Option<HttpOrigin>,
    /// The App Service secret the operator chose, if any.
    pub(super) identity_header: Option<String>,
    pub(super) json: bool,
    /// The file `--request-log` names, if any.
    pub(super) request_log: Option<PathBuf>,
}

/// Checks the arguments and plans the listeners, as [`plan_services`] does, then adds the managed
/// identity listener when an origin asks for it. That listener has a port of its own, and the
/// App Service secret option needs it.
pub(super) fn plan(mut arguments: Arguments) -> Result<Plan, io::Result<ExitCode>> {
    let managed_identity = arguments.managed_identity.take();
    let identity_header = arguments.identity_header.take();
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
    Ok(plan)
}

/// Checks that the arguments name one port for each service and a certificate for each HTTPS
/// host, then puts each service on its own listener, except that HTTPS services with the same
/// port and different hosts share one. The plan it returns has no managed identity listener.
fn plan_services(arguments: Arguments) -> Result<Plan, io::Result<ExitCode>> {
    let Arguments {
        ports,
        origins,
        host_certificates,
        json,
        request_log,
        ..
    } = arguments;
    let (origin_options, origins): (Vec<Option<&'static str>>, Vec<Option<HttpsOrigin>>) = origins
        .into_iter()
        .map(|origin| {
            origin.map_or((None, None), |(option, origin)| {
                (Some(option), Some(origin))
            })
        })
        .unzip();
    for (service, (port, option)) in SERVICES.iter().zip(ports.iter().zip(&origin_options)) {
        if let (Some(_), Some(option)) = (port, option) {
            return Err(usage_problem(&format!(
                "{} and {option} both set the {} listener. Use one of them.",
                service.option, service.listener
            )));
        }
    }
    if !host_certificates.is_empty() && origins.iter().all(Option::is_none) {
        return Err(usage_problem(
            "--host-certificate needs an HTTPS listener to serve it on. Choose one with an origin \
             option, such as --graph-origin.",
        ));
    }
    for (service, origin) in SERVICES.iter().zip(&origins) {
        let Some(origin) = origin else { continue };
        if origin.host != "127.0.0.1" && !local_name(&origin.host) {
            return Err(usage_problem(&format!(
                "The {} origin {} must use localhost, a .localhost subdomain, or 127.0.0.1.",
                service.listener, origin.given
            )));
        }
        if !certified(&origin.host, &host_certificates) {
            return Err(usage_problem(&format!(
                "The {} origin {} names a host Azure Double has no certificate for. Give its \
                 certificate with --host-certificate {}=<certificate>,<key>, or use localhost or \
                 127.0.0.1.",
                service.listener, origin.given, origin.host
            )));
        }
    }
    if let Some(files) = host_certificates
        .iter()
        .find(|files| !local_name(&files.name))
    {
        return Err(usage_problem(&format!(
            "--host-certificate name {} must use localhost or a .localhost subdomain.",
            files.name
        )));
    }
    let chosen_by: Vec<&'static str> = SERVICES
        .iter()
        .zip(&origin_options)
        .map(|(service, option)| option.unwrap_or(service.option))
        .collect();
    let mut listeners: Vec<ListenerPlan> = Vec::new();
    let mut listener_of = Vec::with_capacity(SERVICES.len());
    for (index, (service, port)) in SERVICES.iter().zip(ports).enumerate() {
        let origin = origins[index].as_ref();
        let port = origin.map_or(port.unwrap_or(service.port), |origin| origin.port);
        let shared = listeners
            .iter()
            .position(|listener| port != 0 && listener.port == port);
        let Some(at) = shared else {
            listener_of.push(listeners.len());
            listeners.push(ListenerPlan {
                port,
                services: vec![index],
            });
            continue;
        };
        let others = &listeners[at].services;
        let problem = match origin {
            Some(origin) if origins[others[0]].is_some() => others.iter().find_map(|&other| {
                let theirs = origins[other].as_ref().map(|theirs| names(other, theirs))?;
                names(index, origin)
                    .into_iter()
                    .find(|name| theirs.contains(name))
                    .map(|name| {
                        format!(
                            "{} and {} both serve {name} on port",
                            chosen_by[other], chosen_by[index]
                        )
                    })
            }),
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
        listener_of.push(at);
    }
    Ok(Plan {
        listeners,
        origins,
        listener_of,
        chosen_by,
        host_certificates,
        managed_identity: None,
        identity_header: None,
        json,
        request_log,
    })
}

/// The host names the service at `index` in [`SERVICES`] has on its listener with `origin`: the
/// origin's host and, for the sign-in authority, [`AUTHORITY_DISCOVERY_HOST`].
fn names(index: usize, origin: &HttpsOrigin) -> Vec<&str> {
    let mut names = vec![origin.host.as_str()];
    if SERVICES[index].host == Host::Authority && origin.host != AUTHORITY_DISCOVERY_HOST {
        names.push(AUTHORITY_DISCOVERY_HOST);
    }
    names
}

fn local_name(name: &str) -> bool {
    is_local_dns_name(name.strip_prefix("*.").unwrap_or(name))
}

/// Whether Azure Double has a certificate for an origin's host. The installation root's leaf
/// covers `localhost` and `127.0.0.1`. Any other host needs a host certificate whose name is the
/// host or, for a host that isn't a wildcard, a wildcard that covers it.
fn certified(host: &str, host_certificates: &[HostCertificateFiles]) -> bool {
    authority_leaf_covers(host)
        || host_certificates
            .iter()
            .any(|files| host_matches(&files.name, host))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{HostCertificateFiles, certified};

    fn certificate(name: &str) -> HostCertificateFiles {
        HostCertificateFiles {
            name: name.to_owned(),
            certificate: PathBuf::from("host.pem"),
            key: PathBuf::from("host.key"),
        }
    }

    #[test]
    fn the_installation_root_certifies_localhost_and_its_address() {
        assert!(certified("localhost", &[]));
        assert!(certified("127.0.0.1", &[]));
        assert!(!certified("graph.microsoft.com", &[]));
    }

    #[test]
    fn a_host_certificate_certifies_its_name_and_a_wildcard_the_names_under_it() {
        let certificates = [
            certificate("Graph.Microsoft.com"),
            certificate("*.vault.azure.net"),
        ];

        assert!(certified("graph.microsoft.com", &certificates));
        assert!(certified("*.vault.azure.net", &certificates));
        assert!(certified("contoso.vault.azure.net", &certificates));
        assert!(!certified("a.b.vault.azure.net", &certificates));
        assert!(!certified("vault.azure.net", &certificates));
    }

    #[test]
    fn an_exact_certificate_does_not_certify_a_wildcard_origin() {
        let certificates = [certificate("contoso.vault.azure.net")];

        assert!(!certified("*.vault.azure.net", &certificates));
    }
}
