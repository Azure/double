//! The `azure-double start` command. It runs the portal and each emulated Azure service, each on
//! its own listener, and prints what a client needs to reach them.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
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
mod report;

use origin::{HostCertificateFiles, HttpsOrigin};
use report::{banner, help, ready_json};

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

/// The listeners to run, once the arguments pass every check.
struct Plan {
    /// Each listener's port and, for an HTTPS listener, its origin, in [`SERVICES`] order.
    listeners: Vec<(u16, Option<HttpsOrigin>)>,
    /// The option that chose each listener's port, for messages, in [`SERVICES`] order.
    chosen_by: Vec<&'static str>,
    host_certificates: Vec<HostCertificateFiles>,
    json: bool,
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
    let tls = if plan.listeners.iter().any(|(_, origin)| origin.is_some()) {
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
    let listeners: Vec<Listener> = SERVICES
        .iter()
        .zip(plan.listeners)
        .map(|(service, (port, origin))| Listener {
            host: service.host,
            port,
            transport: match origin.zip(tls.clone()) {
                Some((origin, tls)) => Transport::Https {
                    name: origin.host,
                    tls,
                },
                None => Transport::Http,
            },
        })
        .collect();
    let json = plan.json;
    let reported = server::run(listeners, providers, catalog, faults, requests, |origins| {
        let text = if json {
            ready_json(origins)
        } else {
            banner(origins)
        };
        let mut stdout = io::stdout().lock();
        stdout.write_all(text.as_bytes())?;
        stdout.flush()
    });
    let message = match reported {
        Ok(()) => return Ok(ExitCode::SUCCESS),
        Err(Failure::Bind { host, port, source }) => {
            let index = SERVICES
                .iter()
                .position(|service| service.host == host)
                .expect("start runs only these hosts");
            let listener = SERVICES[index].listener;
            let option = plan.chosen_by[index];
            if source.kind() == io::ErrorKind::AddrInUse {
                format!(
                    "Port {port} is already in use, so the {listener} listener can't start. Stop \
                     the program that uses it, or choose another port with {option}."
                )
            } else {
                format!(
                    "The {listener} listener can't listen on port {port}: {source}. Choose \
                     another port with {option}."
                )
            }
        }
        Err(Failure::Io(error)) => format!("Azure Double could not run: {error}"),
    };
    writeln!(io::stderr().lock(), "{message}")?;
    Ok(ExitCode::FAILURE)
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

/// Checks that the arguments name one port for each listener, a certificate for each HTTPS
/// host, and a different port for each listener.
fn plan(arguments: Arguments) -> Result<Plan, io::Result<ExitCode>> {
    let Arguments {
        ports,
        origins,
        host_certificates,
        json,
        request_log,
    } = arguments;
    for (service, (port, origin)) in SERVICES.iter().zip(ports.iter().zip(&origins)) {
        if let (Some(_), Some((option, _))) = (port, origin) {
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
        let Some((_, origin)) = origin else { continue };
        let certified = matches!(origin.host.as_str(), "localhost" | "127.0.0.1")
            || host_certificates
                .iter()
                .any(|files| files.name == origin.host);
        if !certified {
            return Err(usage_problem(&format!(
                "The {} origin {} names a host Azure Double has no certificate for. Give its \
                 certificate with --host-certificate {}=<certificate>,<key>, or use localhost or \
                 127.0.0.1.",
                service.listener, origin.given, origin.host
            )));
        }
    }
    let mut listeners = Vec::with_capacity(SERVICES.len());
    let mut chosen_by = Vec::with_capacity(SERVICES.len());
    for ((service, port), origin) in SERVICES.iter().zip(ports).zip(origins) {
        if let Some((option, origin)) = origin {
            listeners.push((origin.port, Some(origin)));
            chosen_by.push(option);
        } else {
            listeners.push((port.unwrap_or(service.port), None));
            chosen_by.push(service.option);
        }
    }
    let chosen_ports: Vec<u16> = listeners.iter().map(|(port, _)| *port).collect();
    if let Some((first, second)) = shared_port(&chosen_ports) {
        let problem = format!(
            "{} and {} both choose port",
            chosen_by[first], chosen_by[second]
        );
        let port = OsString::from(chosen_ports[first].to_string());
        return Err(usage_error(&problem, &port, HELP_COMMAND));
    }
    Ok(Plan {
        listeners,
        chosen_by,
        host_certificates,
        json,
        request_log,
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

/// Finds the first two listeners given the same port, other than 0, which lets the operating
/// system pick a different free port for each.
fn shared_port(ports: &[u16]) -> Option<(usize, usize)> {
    ports.iter().enumerate().find_map(|(first, port)| {
        let second = ports[first + 1..]
            .iter()
            .position(|other| *port != 0 && other == port)?;
        Some((first, first + 1 + second))
    })
}
