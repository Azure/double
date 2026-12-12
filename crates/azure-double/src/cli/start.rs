//! The `azure-double start` command. It runs the portal and each emulated Azure service, each on
//! its own listener unless HTTPS services share a port, and prints what a client needs to reach
//! them.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_provider::{Host, Provider, usage_error};
use azure_double_tls::{HostCertificate, HostResolver, InstallationRoot, server_config};
use tokio_rustls::TlsAcceptor;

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
    let tls = if plan.origins.iter().any(Option::is_some) {
        match tls_acceptor(&plan.host_certificates) {
            Ok(tls) => Some(tls),
            Err(message) => {
                writeln!(io::stderr().lock(), "{message}")?;
                return Ok(ExitCode::FAILURE);
            }
        }
    } else {
        None
    };
    let listeners: Vec<Listener> = plan
        .listeners
        .iter()
        .map(|listener| {
            let first = listener.services[0];
            let transport = match (&plan.origins[first], &tls) {
                (Some(_), Some(tls)) => Transport::Https {
                    hosts: listener
                        .services
                        .iter()
                        .filter_map(|&index| {
                            let origin = plan.origins[index].as_ref()?;
                            Some((SERVICES[index].host, origin.host.clone()))
                        })
                        .collect(),
                    tls: tls.clone(),
                },
                _ => Transport::Http(SERVICES[first].host),
            };
            Listener {
                port: listener.port,
                transport,
            }
        })
        .collect();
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

/// The TLS acceptor every HTTPS listener shares. It presents an operator's certificate to a
/// client that asks for that certificate's host, and a new leaf from the installation root to
/// every other client. The first HTTPS listener creates the installation root. An `Err` holds
/// the message that explains why HTTPS can't start.
fn tls_acceptor(host_certificates: &[HostCertificateFiles]) -> Result<TlsAcceptor, String> {
    let state = state_directory().ok_or(NO_STATE_DIRECTORY)?;
    https_acceptor(&state, host_certificates)
        .map_err(|error| format!("Azure Double can't serve HTTPS: {error}"))
}

fn https_acceptor(
    state: &Path,
    host_certificates: &[HostCertificateFiles],
) -> Result<TlsAcceptor, Box<dyn Error>> {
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
    let resolver = HostResolver::new(leaf, hosts)?;
    Ok(server::tls_acceptor(server_config(Arc::new(resolver))?))
}
