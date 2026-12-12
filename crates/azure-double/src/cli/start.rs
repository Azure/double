//! The `azure-double start` command. It runs the portal and each emulated Azure service, each on
//! its own listener, and prints what a client needs to reach them.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_provider::{Host, Origins, Provider, usage_error};
use azure_double_tls::{HostCertificate, HostResolver, InstallationRoot, server_config};
use hyper::Uri;
use serde_json::{Map, Value, json};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::pki_types::{IpAddr, ServerName};

use super::certificate::{NO_STATE_DIRECTORY, now, state_directory};
use crate::faults::Faults;
use crate::management::Catalog;
use crate::requests::{self, Requests};
use crate::server::{self, Failure, Listener, Transport};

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

/// The name the printed Azure CLI commands register the endpoints under.
const CLOUD: &str = "AzureDouble";

/// The audience of the Resource Manager tokens that the printed command makes the Azure CLI ask
/// for: the public cloud's `active_directory_resource_id`
/// (<https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L371>).
/// The Azure CLI asks for every Resource Manager token for that value followed by `/.default`
/// (<https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L141>),
/// so its tokens carry the audience that Resource Manager accepts, not the listener's address.
const ARM_AUDIENCE: &str = "https://management.core.windows.net/";

const HELP_HEAD: &str = "\
Usage: azure-double start [--<listener>-port <port> | --<listener>-origin <origin>]...
                          [--host-certificate <name>=<certificate>,<key>]... [--request-log <path>]
                          [--output json]

Runs Azure Double on 127.0.0.1 in the foreground: the portal and each emulated Azure service,
each on its own listener. The portal serves plain HTTP, and each other listener does too unless
its origin option makes it serve HTTPS. Once every listener accepts connections, standard output lists each endpoint and the
'az cloud register' command that points the Azure CLI at them. Ctrl+C, SIGINT, or SIGTERM stops
every listener, and the command exits with status 0.

Options:
";

const HELP_TAIL: &str = "\
With a port of 0, the operating system picks a free port.

An origin is https://<host> or https://<host>:<port>, and its port defaults to 443. The listener
still listens on 127.0.0.1, so clients must resolve <host> to 127.0.0.1. Its certificate comes
from the installation root, which certifies localhost, 127.0.0.1, and <vault>.vault.localhost;
'azure-double certificate --help' shows how clients can trust it. Any other host needs the
operator's own certificate and key, as PEM files, through --host-certificate. Each HTTPS listener
presents the certificate for the host name the client asks for.
";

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

/// An HTTPS origin given on the command line.
struct HttpsOrigin {
    /// The value as given, for messages.
    given: String,
    /// The host, in lowercase.
    host: String,
    port: u16,
}

impl HttpsOrigin {
    /// Parses `https://<host>` or `https://<host>:<port>`, with an optional trailing `/`. The
    /// host is a DNS name or an IPv4 address, since every listener listens on `127.0.0.1`.
    fn parse(given: &str) -> Option<Self> {
        let scheme = given.get(..8)?;
        if !scheme.eq_ignore_ascii_case("https://") {
            return None;
        }
        let rest = &given[8..];
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.contains(['/', '?', '#', '@', '[', ']']) {
            return None;
        }
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
                (host, port.parse().ok()?)
            }
            Some(_) => return None,
            None => (authority, 443),
        };
        match ServerName::try_from(host).ok()? {
            ServerName::DnsName(_) if !host.ends_with('.') => {}
            ServerName::IpAddress(IpAddr::V4(_)) => {}
            _ => return None,
        }
        Some(Self {
            given: given.to_owned(),
            host: host.to_ascii_lowercase(),
            port,
        })
    }
}

/// A `--host-certificate <name>=<certificate>,<key>` value.
struct HostCertificateFiles {
    name: String,
    certificate: PathBuf,
    key: PathBuf,
}

impl HostCertificateFiles {
    /// Splits the value at its first `=` and then at the first `,` after it.
    fn parse(value: &str) -> Option<Self> {
        let (name, files) = value.split_once('=')?;
        let (certificate, key) = files.split_once(',')?;
        if name.is_empty() || certificate.is_empty() || key.is_empty() {
            return None;
        }
        Some(Self {
            name: name.to_ascii_lowercase(),
            certificate: PathBuf::from(certificate),
            key: PathBuf::from(key),
        })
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

/// The help, with lines for each listener's port and origin options.
fn help() -> String {
    let options: Vec<(String, String)> = SERVICES
        .iter()
        .flat_map(|service| {
            let port = (
                format!("{} <port>", service.option),
                format!(
                    "The {} listener's plain-HTTP port. Default: {}.",
                    service.listener, service.port
                ),
            );
            let origin = service.origin.map(|origin| {
                (
                    format!("{origin} <origin>"),
                    format!(
                        "Serve the {} listener over HTTPS at <origin>.",
                        service.listener
                    ),
                )
            });
            [Some(port), origin].into_iter().flatten()
        })
        .chain([
            (
                "--host-certificate <name>=<certificate>,<key>".to_owned(),
                "Present this PEM certificate and key to HTTPS".to_owned(),
            ),
            (
                String::new(),
                "clients that ask for <name>. Repeatable.".to_owned(),
            ),
            (
                "--output json".to_owned(),
                "Report readiness as one JSON object:".to_owned(),
            ),
            (
                String::new(),
                "{\"ready\":true,\"endpoints\":{\"portal\":\"<url>\", ...}}".to_owned(),
            ),
            (
                "--request-log <path>".to_owned(),
                "Also append each request to this file as JSON Lines.".to_owned(),
            ),
            ("--help".to_owned(), "Show this help.".to_owned()),
        ])
        .collect();
    let width = options
        .iter()
        .map(|(option, _)| option.len())
        .max()
        .unwrap_or_default();
    let mut text = String::from(HELP_HEAD);
    for (option, summary) in &options {
        let padding = " ".repeat(width - option.len());
        text.extend(["  ", option, &padding, "  ", summary, "\n"]);
    }
    text.extend(["\n", HELP_TAIL]);
    text
}

/// The origin of `host`, which every listener `start` runs has.
fn endpoint(origins: &Origins, host: Host) -> &str {
    origins.get(host).unwrap_or_default()
}

/// Readiness as one JSON object, such as
/// `{"endpoints":{"authority":"http://127.0.0.1:7402/",...},"ready":true}`.
fn ready_json(origins: &Origins) -> String {
    let endpoints: Map<String, Value> = SERVICES
        .iter()
        .map(|service| {
            (
                service.host.name().to_owned(),
                Value::from(endpoint(origins, service.host)),
            )
        })
        .collect();
    format!("{}\n", json!({ "ready": true, "endpoints": endpoints }))
}

/// The startup banner: each endpoint, then the Azure CLI commands that register and select them.
///
/// The option names, and the endpoints the Azure CLI reads, come from azure-cli 2.94.1:
/// `azure/cli/core/cloud.py` and `azure/cli/command_modules/cloud/custom.py`. `az cloud register`
/// requires the Resource Manager endpoint, the sign-in authority, and the audience of Resource
/// Manager tokens. The Azure CLI also reads the Microsoft Graph endpoint for its `az ad` and
/// `az role` commands and the Key Vault DNS suffix for its `az keyvault` commands. It fills in its
/// management endpoint from the Resource Manager endpoint, and it reads its other endpoints and
/// suffixes only for services that Azure Double doesn't emulate, so the commands leave them unset.
fn banner(origins: &Origins) -> String {
    let width = SERVICES
        .iter()
        .map(|service| service.label.len())
        .max()
        .unwrap_or_default();
    let mut endpoints = String::new();
    for service in &SERVICES {
        let padding = " ".repeat(width - service.label.len());
        let url = endpoint(origins, service.host);
        endpoints.extend(["  ", service.label, &padding, "  ", url, "\n"]);
    }
    let resource_manager = endpoint(origins, Host::ResourceManager);
    // The Azure CLI writes the public cloud's sign-in authority without a trailing slash and
    // its other endpoints with one, so the commands do the same.
    let authority = endpoint(origins, Host::Authority).trim_end_matches('/');
    let graph = endpoint(origins, Host::Graph);
    // The Azure CLI reaches a vault at `https://` followed by the vault's name and this suffix, as
    // it reaches `https://<name>.vault.azure.net` in the public cloud. Names under `localhost`
    // are reserved for this machine, and the port is the Key Vault listener's. The suffix names the
    // port even when the origin leaves out its scheme's default, since `https` defaults to 443.
    let key_vault = key_vault_port(endpoint(origins, Host::KeyVault));
    format!(
        "Azure Double is running on this machine. It never stands in for Azure in production.\n\n\
         {endpoints}\nTo use the Azure CLI with Azure Double, register it as a cloud and select \
         it:\n\n  az cloud register --name {CLOUD} --endpoint-resource-manager {resource_manager} \
         --endpoint-active-directory {authority} --endpoint-active-directory-resource-id \
         {ARM_AUDIENCE} --endpoint-microsoft-graph-resource-id {graph} \
         --suffix-keyvault-dns .vault.localhost:{key_vault} --skip-endpoint-discovery\n  \
         az cloud set --name {CLOUD}\n\nPress Ctrl+C to stop.\n"
    )
}

/// The port of the Key Vault listener's origin, which leaves out its scheme's default port.
fn key_vault_port(origin: &str) -> u16 {
    let uri = origin.parse::<Uri>().unwrap_or_default();
    uri.port_u16().unwrap_or(match uri.scheme_str() {
        Some("https") => 443,
        _ => 80,
    })
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Host, Origins};

    use super::{HostCertificateFiles, HttpsOrigin, banner};

    fn parsed(origin: &str) -> Option<(String, u16)> {
        HttpsOrigin::parse(origin).map(|origin| (origin.host, origin.port))
    }

    #[test]
    fn an_origin_without_a_port_uses_443() {
        assert_eq!(
            parsed("https://graph.microsoft.com"),
            Some(("graph.microsoft.com".to_owned(), 443))
        );
        assert_eq!(
            parsed("https://graph.microsoft.com/"),
            Some(("graph.microsoft.com".to_owned(), 443))
        );
    }

    #[test]
    fn an_origin_keeps_its_port_and_lowercases_its_host() {
        assert_eq!(
            parsed("HTTPS://LocalHost:18443"),
            Some(("localhost".to_owned(), 18443))
        );
        assert_eq!(
            parsed("https://127.0.0.1:0/"),
            Some(("127.0.0.1".to_owned(), 0))
        );
    }

    #[test]
    fn an_origin_with_a_malformed_port_or_host_is_refused() {
        for origin in [
            "https://localhost:",
            "https://localhost:+1",
            "https://localhost:65536",
            "https://:443",
            "https://",
            "https://localhost.:443",
            "https://::1",
            "https://local host",
        ] {
            assert!(HttpsOrigin::parse(origin).is_none(), "{origin}");
        }
    }

    #[test]
    fn a_host_certificate_splits_at_the_first_equals_sign_and_comma() {
        let files =
            HostCertificateFiles::parse("Graph.Microsoft.com=/certs/a=b.pem,/certs/key,1.pem")
                .expect("a valid value");
        assert_eq!(files.name, "graph.microsoft.com");
        assert_eq!(files.certificate.to_str(), Some("/certs/a=b.pem"));
        assert_eq!(files.key.to_str(), Some("/certs/key,1.pem"));
        for value in [
            "graph.microsoft.com",
            "graph.microsoft.com=cert",
            "=cert,key",
            "name=,key",
        ] {
            assert!(HostCertificateFiles::parse(value).is_none(), "{value}");
        }
    }

    fn origins(key_vault: &str) -> Origins {
        Origins::new(vec![
            (Host::Portal, "http://127.0.0.1:7400/".to_owned()),
            (Host::ResourceManager, "http://127.0.0.1:7401/".to_owned()),
            (Host::Authority, "http://127.0.0.1:7402/".to_owned()),
            (Host::Graph, "http://127.0.0.1:7403/".to_owned()),
            (Host::KeyVault, key_vault.to_owned()),
        ])
    }

    #[test]
    fn the_key_vault_suffix_names_the_listener_port() {
        let text = banner(&origins("http://127.0.0.1:7404/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.localhost:7404 "),
            "{text}"
        );
    }

    // An origin leaves out port 80, but the Azure CLI reaches a vault over https, whose default
    // port is 443, so the suffix still has to name port 80.
    #[test]
    fn the_key_vault_suffix_names_port_80_when_the_origin_leaves_it_out() {
        let text = banner(&origins("http://127.0.0.1/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.localhost:80 "),
            "{text}"
        );
    }
}
