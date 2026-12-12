//! The `azure-double start` command. It runs the portal and each emulated Azure service, each on
//! its own listener unless HTTPS services share a port, and prints what a client needs to reach
//! them.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_provider::{Host, Provider, usage_error};
use azure_double_tls::{HostCertificate, HostResolver, InstallationRoot, server_config};

use super::certificate::{NO_STATE_DIRECTORY, now, state_directory};
use crate::faults::Faults;
use crate::management::Catalog;
use crate::requests::{self, Requests};
use crate::server::{self, Failure, Listener, Transport};

mod origin;
mod plan;
mod report;

use origin::{HostCertificateFiles, HttpsOrigin};
use plan::{Plan, plan};
use report::{Reach, banner, help, ready_json};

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
    Output,
    RequestLog,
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
        (arg == "--output").then_some(Self::Output)
    }
}

/// What the command line asks for.
struct Arguments {
    ports: [Option<u16>; SERVICES.len()],
    /// Each listener's origin and the option that gave it.
    origins: [Option<(&'static str, HttpsOrigin)>; SERVICES.len()],
    host_certificates: Vec<HostCertificateFiles>,
    json: bool,
    /// The file `--request-log` names, if any.
    request_log: Option<PathBuf>,
}

pub(super) fn run(
    args: impl Iterator<Item = OsString>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    faults: Arc<Faults>,
    requests: Arc<Requests>,
) -> io::Result<ExitCode> {
    let plan = match parse(args).and_then(plan) {
        Ok(plan) => plan,
        Err(exit) => return exit,
    };
    if let Some(path) = &plan.request_log {
        match requests::open_file(path) {
            Ok(file) => requests.append_to(file),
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
    let listeners = match listeners(&plan) {
        Ok(listeners) => listeners,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let reported = server::run(
        listeners,
        providers,
        catalog,
        faults,
        requests,
        |origins, ports| {
            let text = if plan.json {
                ready_json(origins, &reach(&plan, ports))
            } else {
                banner(origins)
            };
            let mut stdout = io::stdout().lock();
            stdout.write_all(text.as_bytes())?;
            stdout.flush()
        },
    );
    let message = match reported {
        Ok(()) => return Ok(ExitCode::SUCCESS),
        Err(Failure::Bind {
            listener,
            port,
            source,
        }) => {
            let services = &plan.listeners[listener].services;
            let options = in_words(services.iter().map(|&index| plan.chosen_by[index]));
            let listener = match services.as_slice() {
                [index] => format!("the {} listener", SERVICES[*index].listener),
                _ => format!(
                    "the listener that {} share",
                    in_words(services.iter().map(|&index| SERVICES[index].listener))
                ),
            };
            if source.kind() == io::ErrorKind::AddrInUse {
                format!(
                    "Port {port} is already in use, so {listener} can't start. Stop the program \
                     that uses it, or choose another port with {options}."
                )
            } else {
                format!(
                    "{} can't listen on port {port}: {source}. Choose another port with \
                     {options}.",
                    capitalized(&listener)
                )
            }
        }
        Err(Failure::Io(error)) => format!("Azure Double could not run: {error}"),
    };
    writeln!(io::stderr().lock(), "{message}")?;
    Ok(ExitCode::FAILURE)
}

/// Where clients reach each service, in [`SERVICES`] order, given the port each listener in the
/// plan is bound to.
fn reach(plan: &Plan, ports: &[u16]) -> Vec<Reach> {
    plan.origins
        .iter()
        .zip(&plan.listener_of)
        .map(|(origin, &listener)| {
            let (scheme, host) = match origin {
                Some(origin) => ("https", origin.host.clone()),
                None => ("http", Ipv4Addr::LOCALHOST.to_string()),
            };
            Reach {
                scheme,
                host,
                port: ports[listener],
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
        json: false,
        request_log: None,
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
            StartOption::Output if value == "json" => {
                arguments.json = true;
                continue;
            }
            StartOption::Output => "Unsupported output format",
            StartOption::RequestLog => {
                arguments.request_log = Some(PathBuf::from(value));
                continue;
            }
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
fn listeners(plan: &Plan) -> Result<Vec<Listener>, String> {
    let resolver = if plan.origins.iter().any(Option::is_some) {
        Some(host_resolver(&plan.host_certificates)?)
    } else {
        None
    };
    plan.listeners
        .iter()
        .map(|listener| {
            let first = listener.services[0];
            let transport = match (&plan.origins[first], &resolver) {
                (Some(_), Some(resolver)) => {
                    let hosts = https_hosts(plan, &listener.services);
                    let names = hosts.iter().map(|(_, name)| name.clone());
                    let config = server_config(Arc::new(resolver.for_names(names)))
                        .map_err(https_problem)?;
                    Transport::Https {
                        hosts,
                        tls: server::tls_acceptor(config),
                    }
                }
                _ => Transport::Http(SERVICES[first].host),
            };
            Ok(Listener {
                port: listener.port,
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

/// The resolver each HTTPS listener's own resolver comes from: a new leaf from the installation
/// root, and each operator's certificate. The first HTTPS listener creates the installation root.
/// An `Err` holds the message that explains why HTTPS can't start.
fn host_resolver(host_certificates: &[HostCertificateFiles]) -> Result<HostResolver, String> {
    let state = state_directory().ok_or(NO_STATE_DIRECTORY)?;
    load_resolver(&state, host_certificates).map_err(https_problem)
}

fn load_resolver(
    state: &Path,
    host_certificates: &[HostCertificateFiles],
) -> Result<HostResolver, Box<dyn Error>> {
    let now = now();
    let root = InstallationRoot::load_or_create(state, now)?;
    let leaf = root.issue_authority_leaf(now)?;
    let hosts = host_certificates
        .iter()
        .map(|files| {
            HostCertificate::load(&files.name, &files.certificate, &files.key)
                .map_err(|error| -> Box<dyn Error> { Box::new(error) })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(HostResolver::new(leaf, hosts)?)
}

/// The message that explains why HTTPS can't start.
fn https_problem(error: impl Display) -> String {
    format!("Azure Double can't serve HTTPS: {error}")
}
