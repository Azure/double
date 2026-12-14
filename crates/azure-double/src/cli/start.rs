//! The `azure-double start` command. It runs the portal and each emulated Azure service, each on
//! its own listener unless HTTPS services share a port, and the managed identity listener when
//! asked to, and prints what a client needs to reach them.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::SystemTime;

use azure_double_provider::registry::Registry;
use azure_double_provider::{Host, usage_error};
use azure_double_tls::{
    HostCertificate, HostResolver, InstallationRoot, host_matches, server_config,
};

use super::certificate::{NO_STATE_DIRECTORY, now, state_directory};
use crate::assembly::Assembly;
use crate::requests;
use crate::server::{self, Failure, Listener, Transport};

mod managed_identity;
mod origin;
mod plan;
mod report;

use managed_identity::HttpOrigin;
use origin::{HostCertificateFiles, HttpsOrigin};
use plan::{Plan, plan};
use report::{ManagedIdentity, Reach, banner, help, ready_json};

/// One listener that `start` runs.
struct Service {
    host: Host,
    /// Labels the endpoint in the startup banner.
    label: &'static str,
    /// Names the listener in help and errors, as in "the portal listener".
    listener: &'static str,
    /// The option that sets the listener's port.
    option: &'static str,
    /// The option that makes the listener serve HTTPS at an origin. The portal has none, since
    /// the management commands reach it only over plain HTTP.
    origin: Option<&'static str>,
    /// The port the listener uses without its option. The defaults are fixed, so a cloud
    /// registered with the Azure CLI keeps working each time Azure Double starts.
    port: u16,
}

/// The listeners `start` runs, in the order it reports them.
const SERVICES: [Service; 5] = [
    Service {
        host: Host::Portal,
        label: "Portal",
        listener: "portal",
        option: "--portal-port",
        origin: None,
        port: 7400,
    },
    Service {
        host: Host::ResourceManager,
        label: "Resource Manager",
        listener: "Resource Manager",
        option: "--resource-manager-port",
        origin: Some("--resource-manager-origin"),
        port: 7401,
    },
    Service {
        host: Host::Authority,
        label: "Sign-in authority",
        listener: "sign-in authority",
        option: "--authority-port",
        origin: Some("--authority-origin"),
        port: 7402,
    },
    Service {
        host: Host::Graph,
        label: "Microsoft Graph",
        listener: "Microsoft Graph",
        option: "--graph-port",
        origin: Some("--graph-origin"),
        port: 7403,
    },
    Service {
        host: Host::KeyVault,
        label: "Key Vault",
        listener: "Key Vault",
        option: "--key-vault-port",
        origin: Some("--key-vault-origin"),
        port: 7404,
    },
];

/// The name MSAL.NET sends instance discovery to for an authority whose host isn't a Microsoft
/// cloud's. It sends the request to `https://login.microsoftonline.com/common/discovery/instance`
/// on port 443, and adds the authority's port only for an authority whose host is this name
/// (`NetworkMetadataProvider.ComputeHttpEndpoint` in MSAL.NET 4.93.0). The authority's listener
/// serves this name too, and no other listener does, so a request for it reaches the authority or
/// is refused.
const AUTHORITY_DISCOVERY_HOST: &str = "login.microsoftonline.com";

const HELP_COMMAND: &str = "azure-double start --help";

/// An option `start` takes, each followed by a value.
enum StartOption {
    /// A listener's port option, by its index in [`SERVICES`].
    Port(usize),
    /// A listener's origin option, by its index in [`SERVICES`], and the option's name.
    Origin(usize, &'static str),
    HostCertificate,
    ManagedIdentityOrigin,
    ManagedIdentityHeader,
    Output,
    RequestLog,
    Bind,
    Service,
}

impl StartOption {
    fn parse(arg: &OsStr) -> Option<Self> {
        if let Some(index) = SERVICES.iter().position(|service| arg == service.option) {
            return Some(Self::Port(index));
        }
        let origin = SERVICES.iter().enumerate().find_map(|(index, service)| {
            service
                .origin
                .filter(|origin| arg == *origin)
                .map(|origin| Self::Origin(index, origin))
        });
        if origin.is_some() {
            return origin;
        }
        if arg == "--host-certificate" {
            return Some(Self::HostCertificate);
        }
        if arg == "--request-log" {
            return Some(Self::RequestLog);
        }
        if arg == managed_identity::ORIGIN_OPTION {
            return Some(Self::ManagedIdentityOrigin);
        }
        if arg == managed_identity::HEADER_OPTION {
            return Some(Self::ManagedIdentityHeader);
        }
        if arg == "--bind" {
            return Some(Self::Bind);
        }
        if arg == "--service" {
            return Some(Self::Service);
        }
        (arg == "--output").then_some(Self::Output)
    }
}

/// What the command line asks for.
struct Arguments {
    ports: [Option<u16>; SERVICES.len()],
    /// Each listener's origin and the option that gave it.
    origins: [Option<(&'static str, HttpsOrigin)>; SERVICES.len()],
    host_certificates: Vec<HostCertificateFiles>,
    managed_identity: Option<HttpOrigin>,
    identity_header: Option<String>,
    json: bool,
    /// The file `--request-log` names, if any.
    request_log: Option<PathBuf>,
    /// The addresses `--bind` names, in order.
    binds: Vec<IpAddr>,
    /// The services --service names, in order. Empty starts every service.
    services: Vec<String>,
}

pub(super) fn run(
    args: impl Iterator<Item = OsString>,
    registry: Registry,
) -> io::Result<ExitCode> {
    let plan = match parse(args).and_then(plan) {
        Ok(plan) => plan,
        Err(exit) => return exit,
    };
    // The services are resolved, and each is built, before any listener binds, so a plan that can't
    // run fails with its reason and no port taken.
    let selection: Vec<&str> = plan.services.iter().map(String::as_str).collect();
    let Assembly {
        providers,
        catalog,
        services,
    } = match Assembly::new(registry, &selection) {
        Ok(assembly) => assembly,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    if let Some(path) = &plan.request_log {
        match requests::open_file(path) {
            Ok(file) => services.requests.append_to(file),
            Err(error) => {
                writeln!(
                    io::stderr().lock(),
                    "The file {} that --request-log names can't be opened to append to: {error}",
                    path.display()
                )?;
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    let mut listeners = match listeners(&plan) {
        Ok(listeners) => listeners,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let Ok(secret) = app_service_secret(&plan) else {
        writeln!(
            io::stderr().lock(),
            "Azure Double could not read the operating system's random source to make the App \
             Service secret. Give one with {}.",
            managed_identity::HEADER_OPTION
        )?;
        return Ok(ExitCode::FAILURE);
    };
    if let Some(origin) = &plan.managed_identity {
        // Released clients look for the managed identity endpoints only at the address the origin
        // names, so --bind doesn't move this listener.
        listeners.push(Listener {
            port: origin.port,
            addresses: vec![IpAddr::V4(origin.address)],
            ipv6_loopback: false,
            transport: Transport::Http(Host::ManagedIdentity),
        });
    }
    let reported =
        server::run(
            listeners,
            &providers,
            catalog,
            services,
            secret.clone(),
            |origins, bound| {
                warn_beyond_loopback(&plan.binds)?;
                let managed_identity = plan.managed_identity.as_ref().zip(secret.as_deref()).map(
                    |(origin, secret)| {
                        let sockets = &bound[plan.listeners.len()];
                        ManagedIdentity {
                            reach: Reach {
                                scheme: "http",
                                host: origin.address.to_string(),
                                port: sockets.first().map_or(0, SocketAddr::port),
                                bind: sockets.iter().map(SocketAddr::ip).collect(),
                            },
                            secret,
                        }
                    },
                );
                let text = if plan.json {
                    ready_json(origins, &reach(&plan, bound), managed_identity.as_ref())
                } else {
                    banner(origins, managed_identity.as_ref())
                };
                let mut stdout = io::stdout().lock();
                stdout.write_all(text.as_bytes())?;
                stdout.flush()
            },
        );
    let message = match reported {
        Ok(()) => return Ok(ExitCode::SUCCESS),
        Err(failure) => failure_message(&plan, failure),
    };
    writeln!(io::stderr().lock(), "{message}")?;
    Ok(ExitCode::FAILURE)
}

/// The App Service secret when the managed identity listener runs: the one the operator chose, or
/// a new random one, or `None` when the listener doesn't run.
fn app_service_secret(plan: &Plan) -> Result<Option<String>, NoRandomSource> {
    if plan.managed_identity.is_none() {
        return Ok(None);
    }
    plan.identity_header
        .clone()
        .or_else(managed_identity::new_secret)
        .map(Some)
        .ok_or(NoRandomSource)
}

/// The operating system's random source couldn't be read.
struct NoRandomSource;

/// Explains why the servers in `plan` stopped with `failure`.
fn failure_message(plan: &Plan, failure: Failure) -> String {
    match failure {
        Failure::Bind {
            listener,
            port,
            source,
            ..
        } if listener == plan.listeners.len() => {
            managed_identity_bind_failure(plan.managed_identity.as_ref(), port, &source)
        }
        Failure::Bind {
            listener,
            address,
            port,
            source,
        } => {
            let services = &plan.listeners[listener].services;
            let options = in_words(services.iter().map(|&index| plan.chosen_by[index]));
            let listener = match services.as_slice() {
                [index] => format!("the {} listener", SERVICES[*index].listener),
                _ => format!(
                    "the listener that {} share",
                    in_words(services.iter().map(|&index| SERVICES[index].listener))
                ),
            };
            let place = if address == IpAddr::V4(Ipv4Addr::LOCALHOST) {
                String::new()
            } else {
                format!(" on {address}")
            };
            if source.kind() == io::ErrorKind::AddrInUse {
                format!(
                    "Port {port}{place} is already in use, so {listener} can't start. Stop the \
                     program that uses it, or choose another port with {options}."
                )
            } else if cfg!(target_os = "linux")
                && source.kind() == io::ErrorKind::PermissionDenied
                && port < 1024
            {
                format!(
                    "{} can't listen on port {port}{place}: {source}. {}",
                    capitalized(&listener),
                    super::hosts::low_port_advice(&options)
                )
            } else if plan.binds.contains(&address) {
                format!(
                    "{} can't listen on {address}: {source}. Choose an address this machine has \
                     with --bind.",
                    capitalized(&listener)
                )
            } else {
                format!(
                    "{} can't listen on port {port}{place}: {source}. Choose another port with \
                     {options}.",
                    capitalized(&listener)
                )
            }
        }
        Failure::Io(error) => format!("Azure Double could not run: {error}"),
    }
}

/// Explains why the managed identity listener at `origin` couldn't listen on `port`.
fn managed_identity_bind_failure(
    origin: Option<&HttpOrigin>,
    port: u16,
    source: &io::Error,
) -> String {
    let listener = managed_identity::LISTENER;
    let option = managed_identity::ORIGIN_OPTION;
    match source.kind() {
        io::ErrorKind::AddrNotAvailable => {
            let address = origin.map_or(Ipv4Addr::UNSPECIFIED, |origin| origin.address);
            format!(
                "The {listener} listener can't listen on {address}, because no network interface \
                 here has that address. Add the address first, as '{HELP_COMMAND}' describes, or \
                 choose a loopback origin with {option}."
            )
        }
        io::ErrorKind::AddrInUse => format!(
            "Port {port} is already in use, so the {listener} listener can't start. Stop the \
             program that uses it, or choose another port with {option}."
        ),
        _ => format!(
            "The {listener} listener can't listen on port {port}: {source}. Choose another port \
             with {option}."
        ),
    }
}

/// Writes a warning for each address in `binds` beyond loopback, which other machines may reach.
/// The management API has no authentication, so only the portal's listener serves it, and that
/// listener stays on 127.0.0.1 (CWE-306, missing authentication for critical functionality).
fn warn_beyond_loopback(binds: &[IpAddr]) -> io::Result<()> {
    let mut stderr = io::stderr().lock();
    for address in binds.iter().filter(|address| !address.is_loopback()) {
        writeln!(
            stderr,
            "Warning: --bind {address} lets any machine that reaches this address call the \
             emulated services. The portal and the management API stay on 127.0.0.1."
        )?;
    }
    stderr.flush()
}

/// Where clients reach each service, in [`SERVICES`] order, given the sockets each listener in the
/// plan is bound to.
fn reach(plan: &Plan, bound: &[Vec<SocketAddr>]) -> Vec<Reach> {
    plan.origins
        .iter()
        .zip(&plan.listener_of)
        .map(|(origin, &listener)| {
            let sockets = &bound[listener];
            let first = sockets.first();
            let (scheme, host) = match origin {
                Some(origin) => ("https", origin.host.clone()),
                None => (
                    "http",
                    first.map_or_else(
                        || Ipv4Addr::LOCALHOST.to_string(),
                        |socket| server::http_name(socket.ip()),
                    ),
                ),
            };
            Reach {
                scheme,
                host,
                port: first.map_or(0, SocketAddr::port),
                bind: sockets.iter().map(SocketAddr::ip).collect(),
            }
        })
        .collect()
}

/// Reads the command line. An `Err` holds the outcome of a request for help, or of a usage error
/// this has already reported.
fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Arguments, io::Result<ExitCode>> {
    let mut arguments = Arguments {
        ports: [None; SERVICES.len()],
        origins: Default::default(),
        host_certificates: Vec::new(),
        managed_identity: None,
        identity_header: None,
        json: false,
        request_log: None,
        binds: Vec::new(),
        services: Vec::new(),
    };
    while let Some(arg) = args.next() {
        if arg == "--help" {
            let written = io::stdout().lock().write_all(help().as_bytes());
            return Err(written.map(|()| ExitCode::SUCCESS));
        }
        let Some(option) = StartOption::parse(&arg) else {
            return Err(usage_error("Unexpected argument", &arg, HELP_COMMAND));
        };
        let Some(value) = args.next() else {
            return Err(usage_error("Missing a value for", &arg, HELP_COMMAND));
        };
        let text = value.to_str();
        let problem = match option {
            StartOption::Port(index) => match text.and_then(|text| text.parse().ok()) {
                Some(port) => {
                    arguments.ports[index] = Some(port);
                    continue;
                }
                None => "Invalid port",
            },
            StartOption::Origin(index, option) => match text.and_then(HttpsOrigin::parse) {
                Some(origin) => {
                    arguments.origins[index] = Some((option, origin));
                    continue;
                }
                None => "Invalid HTTPS origin",
            },
            StartOption::HostCertificate => match text.and_then(HostCertificateFiles::parse) {
                Some(files) => {
                    arguments.host_certificates.push(files);
                    continue;
                }
                None => "Invalid host certificate",
            },
            StartOption::ManagedIdentityOrigin => match text.and_then(HttpOrigin::parse) {
                Some(origin) => {
                    arguments.managed_identity = Some(origin);
                    continue;
                }
                None => "Invalid HTTP origin",
            },
            StartOption::ManagedIdentityHeader => {
                match text.filter(|text| managed_identity::valid_secret(text)) {
                    Some(secret) => {
                        arguments.identity_header = Some(secret.to_owned());
                        continue;
                    }
                    None => "Invalid identity header",
                }
            }
            StartOption::Output if value == "json" => {
                arguments.json = true;
                continue;
            }
            StartOption::Output => "Unsupported output format",
            StartOption::RequestLog => {
                arguments.request_log = Some(PathBuf::from(value));
                continue;
            }
            StartOption::Service => match text.filter(|text| !text.is_empty()) {
                Some(name) => {
                    arguments.services.push(name.to_owned());
                    continue;
                }
                None => "Invalid service name",
            },
            StartOption::Bind => match text.and_then(|text| text.parse().ok()) {
                // An IPv4-mapped address names an IPv4 address (RFC 4291, section 2.5.5.2), and
                // an IPv6-only socket can't bind it.
                Some(IpAddr::V6(address)) if address.to_ipv4_mapped().is_some() => {
                    "Give --bind the IPv4 form of the IPv4-mapped address"
                }
                Some(address) => {
                    arguments.binds.push(address);
                    continue;
                }
                None => "Invalid bind address",
            },
        };
        return Err(usage_error(problem, &value, HELP_COMMAND));
    }
    Ok(arguments)
}

/// Joins `items` as a list in a sentence: "a", "a and b", or "a, b, and c".
fn in_words<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let items: Vec<&str> = items.collect();
    match items.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// `text` with its first letter in uppercase.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Writes a usage problem that isn't about one argument, and returns exit status 2, as
/// [`usage_error`] does.
fn usage_problem(problem: &str) -> io::Result<ExitCode> {
    writeln!(
        io::stderr().lock(),
        "{problem} Run '{HELP_COMMAND}' for usage."
    )?;
    Ok(ExitCode::from(2))
}

/// The listeners to run, in the plan's order, each HTTPS listener with a TLS acceptor for its own
/// hosts. An `Err` holds the message that explains why HTTPS can't start.
///
/// Each listener listens on the addresses `--bind` names, or on 127.0.0.1 without it. The
/// portal's listener always listens on 127.0.0.1, since the management API it serves has no
/// authentication. A listener on 127.0.0.1 whose HTTPS hosts include a name under `localhost`
/// also listens on `::1` when this machine has it, since clients can resolve `localhost` to either
/// address, and some, such as those on Debian, try `::1` first.
fn listeners(plan: &Plan) -> Result<Vec<Listener>, String> {
    let resolver = if plan.origins.iter().any(Option::is_some) {
        Some(host_resolver(plan)?)
    } else {
        None
    };
    plan.listeners
        .iter()
        .map(|listener| {
            let first = listener.services[0];
            let transport = match (&plan.origins[first], &resolver) {
                (Some(_), Some((resolver, roots, certificates))) => {
                    let hosts = https_hosts(plan, &listener.services);
                    let names = hosts.iter().map(|(_, name)| name.clone());
                    let config = server_config(Arc::new(resolver.for_names(names)))
                        .map_err(https_problem)?;
                    Transport::Https {
                        hosts,
                        tls: server::tls_acceptor(config),
                        roots: roots.clone(),
                        certificates: certificates.clone(),
                    }
                }
                _ => Transport::Http(SERVICES[first].host),
            };
            let portal = listener
                .services
                .iter()
                .any(|&index| SERVICES[index].host == Host::Portal);
            let (addresses, ipv6_loopback) = if plan.binds.is_empty() || portal {
                let local = match &transport {
                    Transport::Https { hosts, .. } => {
                        hosts.iter().any(|(_, name)| is_local_name(name))
                    }
                    Transport::Http(_) => false,
                };
                (vec![IpAddr::V4(Ipv4Addr::LOCALHOST)], local)
            } else {
                (plan.binds.clone(), false)
            };
            Ok(Listener {
                port: listener.port,
                addresses,
                ipv6_loopback,
                transport,
            })
        })
        .collect()
}

/// The hosts an HTTPS listener serves, each with the name of its origin. The sign-in authority
/// also has [`AUTHORITY_DISCOVERY_HOST`], whatever its origin.
fn https_hosts(plan: &Plan, services: &[usize]) -> Vec<(Host, String)> {
    let mut hosts = Vec::with_capacity(services.len() + 1);
    for &index in services {
        let Some(origin) = &plan.origins[index] else {
            continue;
        };
        let host = SERVICES[index].host;
        hosts.push((host, origin.host.clone()));
        if host == Host::Authority && origin.host != AUTHORITY_DISCOVERY_HOST {
            hosts.push((host, AUTHORITY_DISCOVERY_HOST.to_owned()));
        }
    }
    hosts
}

/// Whether `name` is `localhost` or a name under it, which clients resolve to a loopback address
/// (RFC 6761, section 6.3). `name` can be a wildcard, such as `*.vault.localhost`.
fn is_local_name(name: &str) -> bool {
    name == "localhost" || name.ends_with(".localhost")
}

/// A resolver, the DER of each root to trust, and each operator's name and certificate DER.
type Resolver = (HostResolver, Vec<Vec<u8>>, Vec<(String, Vec<u8>)>);

/// The resolver each HTTPS listener's own resolver comes from: a new authority leaf and each
/// operator's certificate, with the roots every provider trusts and each operator's name and
/// certificate DER, which a provider trusts for the names it lists. The roots are the installation
/// root, when the run needs it, and each certificate that follows the first in an operator's file.
///
/// The operator's certificates load first, so a start that refuses one changes nothing on disk.
/// When they cover every name an HTTPS listener serves, the authority leaf comes from a root that
/// lives only in this process: nothing writes it to disk or trusts it, and it serves only clients
/// that connect to an IP address or send no server name. Otherwise the leaf comes from the
/// installation root, which this creates when it doesn't exist. An `Err` holds the message that
/// explains why HTTPS can't start.
fn host_resolver(plan: &Plan) -> Result<Resolver, String> {
    let hosts = plan
        .host_certificates
        .iter()
        .map(|files| {
            HostCertificate::load(&files.name, &files.certificate, &files.key)
                .map_err(https_problem)
        })
        .collect::<Result<Vec<_>, _>>()?;
    HostResolver::check_distinct(&hosts).map_err(https_problem)?;
    let now = now();
    let installation_root = if needs_installation_root(plan, &hosts) {
        let state = state_directory().ok_or(NO_STATE_DIRECTORY)?;
        Some(InstallationRoot::load_or_create(&state, now).map_err(https_problem)?)
    } else {
        None
    };
    load_resolver(installation_root, hosts, now).map_err(https_problem)
}

/// Whether some name an HTTPS listener serves has no operator's certificate, so that its clients
/// need the installation root's authority leaf. A Key Vault origin that isn't a wildcard serves
/// each vault at `<vault>.vault.localhost` too, which only the authority leaf certifies.
fn needs_installation_root(plan: &Plan, hosts: &[HostCertificate]) -> bool {
    let key_vault_names_vaults = SERVICES.iter().zip(&plan.origins).any(|(service, origin)| {
        service.host == Host::KeyVault
            && origin
                .as_ref()
                .is_some_and(|origin| !origin.host.starts_with("*."))
    });
    key_vault_names_vaults
        || plan.listeners.iter().any(|listener| {
            https_hosts(plan, &listener.services)
                .iter()
                .any(|(_, name)| !hosts.iter().any(|host| host_matches(host.name(), name)))
        })
}

fn load_resolver(
    installation_root: Option<InstallationRoot>,
    hosts: Vec<HostCertificate>,
    now: SystemTime,
) -> Result<Resolver, Box<dyn Error>> {
    let mut roots = Vec::new();
    let leaf = match installation_root {
        Some(root) => {
            roots.push(root.certificate_der().to_vec());
            root.issue_authority_leaf(now)?
        }
        None => InstallationRoot::generate(now)?.issue_authority_leaf(now)?,
    };
    let certificates = hosts
        .iter()
        .map(|host| (host.name().to_owned(), host.certificate_der().to_vec()))
        .collect();
    for issuer in hosts.iter().flat_map(HostCertificate::issuers_der) {
        if !roots
            .iter()
            .any(|known| known.as_slice() == issuer.as_ref())
        {
            roots.push(issuer.to_vec());
        }
    }
    Ok((HostResolver::new(leaf, hosts)?, roots, certificates))
}

/// The message that explains why HTTPS can't start.
fn https_problem(error: impl Display) -> String {
    format!("Azure Double can't serve HTTPS: {error}")
}

#[cfg(test)]
mod tests {
    use super::is_local_name;

    #[test]
    fn localhost_and_the_names_under_it_are_local() {
        assert!(is_local_name("localhost"));
        assert!(is_local_name("contoso.vault.localhost"));
        assert!(is_local_name("*.vault.localhost"));

        assert!(!is_local_name("127.0.0.1"));
        assert!(!is_local_name("graph.microsoft.com"));
        assert!(!is_local_name("notlocalhost"));
        assert!(!is_local_name("localhost.example"));
    }
}
